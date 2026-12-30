// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/DrawerContent.qml
// See LICENSES/Apache-2.0.txt.
//
// Presses, long presses and drags of the icons follow Launcher3 (AOSP android17-qpr2-release) as the QML file
// describes it.
//
// What all apps shows on one screen while it is shown: the search field, the grid of apps and the app menu (no drag
// handle: the dock is what a finger pulls all apps by), laid out for all apps' whole area (allAppsLayout.js:
// Launcher3's specs, in dp through the screen's profile) and drawn in the frame's cutout for it, clipped to its rounded
// corners. All apps comes in led by the dock (ShellState's progress, Profile.drawerGeometry): the content's leading
// edge stays right behind the dock as the dock crosses the screen, and the cutout uncovers it. The frame draws all
// apps' surface under the content (Shaders/frame.frag).
//
// It closes by a drag towards the dock's edge on its header, beside its list or on the list at its top
// (DrawerDragZone.qml), Escape, launching an app (it closes as the app opens, as Launcher3's does) and, on a large
// screen, a tap on the empty sides; the dock, the all apps button, the Super key and IPC close it too (ShellState).
// Presses, long presses and drags of its icons follow Launcher3 (AOSP android17-qpr2-release). A window-level pointer
// (the touch and the pointer PointHandlers on top of everything, which only watch) and the dev player's finger feed one
// path (pointerPress/Move/Release/Cancel, in the screen's logical px): a PressTracker (Widgets/PressTracker.qml) on the
// cell the finger is directly on shows its press after ViewConfiguration.TAP_TIMEOUT, none once the list scrolls or all
// apps moves, and lifts its icon after CheckLongPressHelper's 375 ms (ItemLongClickListener): an app's popup opens
// (AppMenu) and the icon is dragged (Core/DragController.qml) once the finger has gone 16 dp; a folder has no popup and
// is dragged at once, and so is an icon a mouse drags past the slop (CustomEventsTouchHandler.shouldStartMouseDrag).
// While an icon is dragged from here, all apps stays open, its list and its own drags stand still, and this window
// keeps the finger to the end, also once a hover over the drop target bar's Add to desktop has closed all apps
// (DrawerWindow.qml): a drop on another app makes a folder in all apps, on a folder adds to it, on the dock pins it
// there. Folders come first in the list, then the apps, each the most recently used first (appsModel.js listEntries); a
// tap opens one in a panel over the list (Widgets/FolderPanel.qml, Core/FolderState.qml), and an app dragged out of it
// onto all apps' empty space leaves the folder. The visible cells are published as the drop zone "allApps" while all
// apps is open (Core/js/dragTargets.js).
//
// PORT: HyperTK's pointer handler tells a cancel from a release, so `pointerLifted`/`settleLift` are not needed: the
// window-level handlers call `pointer_release` and `pointer_cancel` themselves (docs/SHELL-P3.md section 3). The
// `GridView`'s delegate is an `AppCell` the grid keeps in a map by its item, for `itemAtIndex`'s cell; `ScriptModel`
// is `hypertk::model_from_prop` keyed by the entries' `key`. HyperTK delivers a press to the topmost item that takes
// it and lets an ancestor's drag handler take the gesture past its threshold, so the drag zones are ancestors of what
// they lie over (the header zone holds the search field, the list zone the grid) and the sheet's `TapHandler` (a tap
// beside the columns) is one `TapHandler` on each zone that can lie beside them (header, start, end), with Qt's long
// press threshold (`QStyleHints::mousePressAndHoldInterval`, 800 ms) after which a press is no tap. The grid's
// `bottomMargin` is its flickable's `bottom_margin`; `originY` and `topMargin` are 0. `positionViewAtBeginning` is the list's position set to 0 (a fling stopped first). The keys reach
// `handleKey` as HyperTK's `KeyEvent`s (presses only, as `Keys.onPressed`); Shift+Tab is `ISO_Left_Tab`.
// `Component.onDestruction` is `Drop`.
//
// Owner: p3-drawer-navigation.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::app_drawer::all_apps_layout::{self, DockEdge, Key, Layout, Mode};
use hyper_shell_logic::app_drawer::apps_model::{self, AppItem, DesktopEntry};
use hyper_shell_logic::core::all_apps_folders::{EntryType, GridEntry};
use hyper_shell_logic::core::drag_targets::{AllAppsZone, Source};
use hyper_shell_logic::core::drawer::{self, Axis};
use hyper_shell_logic::core::folder_preview::{self, PanelGrid};
use hyper_shell_logic::core::home_grid;
use hyper_shell_logic::core::home_items::{Container, Item as ModelItem, Kind, Resolved};
use hyper_shell_logic::core::profile::Edge;
use hyper_shell_logic::geometry::{Point, Rect};
use hypertk::core::geom::Point as ItemPoint;
use hypertk::focus::is_press;
use hypertk::input::{Button, Buttons, DeviceClass, DeviceSet, KeyEvent, Keysym};
use hypertk::text::Wrap;
use hypertk::{
    Anim, ClippingRectangle, Delegate, GridView, HAlign, HoverHandler, Item, ItemId, Memo,
    PointHandler, PositionMode, Prop, Rectangle, Subscription, TapHandler, Text, Timer,
};

use crate::app_drawer::app_cell::AppCell;
use crate::app_drawer::app_drawer::AppDrawer;
use crate::app_drawer::app_menu::AppMenu;
use crate::app_drawer::drawer_drag_zone::{DrawerDragZone, ZoneMode};
use crate::app_drawer::scroll_thumb::ScrollThumb;
use crate::app_drawer::search_field::SearchField;
use crate::context::Shell;
use crate::core::drag_controller::{DragItem, DragPhase, Zone};
use crate::core::folder_state::FolderHost;
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{DrawerState, PlayedPointer, PointerPhase};
use crate::services::desktop_entries::AppEntry;
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::folder_panel::FolderPanel;
use crate::widgets::icon;
use crate::widgets::press_tracker::PressTracker;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// `publishLater`: the zone is published at the end of the frame's changes (ms).
const PUBLISH_MS: u64 = 16;
/// `touchCooldown`: no hover for a second after a touch (ms).
const TOUCH_COOLDOWN_MS: u64 = 1000;
/// The search field gives way to the drop target bar (DropTargetBar's DEFAULT_DRAG_FADE_DURATION, ms).
const SEARCH_FADE_MS: u64 = 175;
/// The header's line fades (ms).
const LINE_FADE_MS: u64 = 150;
/// Qt's long press threshold of a `TapHandler` (`QStyleHints::mousePressAndHoldInterval`, ms).
const TAP_LONG_PRESS_MS: u64 = 800;
/// `Qt.Key_F10`.
const F10: Keysym = Keysym(0xffc7);

/// What all apps shows on one screen while it is shown: the search field, the grid of apps and folders, the app menu,
/// the open folder's panel and the drag zones that close it, laid out for all apps' whole area and drawn in the
/// frame's cutout for it. The window fills itself with `item` (its coordinates are the screen's logical px) and binds
/// `drawer_state` and `progress`. A window-level pointer (passive `PointHandler`s for fingers and pens, and for the
/// mouse and the touchpad) and the dev player's finger feed one path: `pointer_press`/`move`/`release`/`cancel`.
pub struct DrawerContent {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `drawerState` (the window binds it).
    pub drawer_state: Prop<DrawerState>,
    /// `progress` (the window binds it).
    pub progress: Prop<f64>,
    /// `screenName`.
    pub screen_name: String,
    /// `open`: opening, open or dragging.
    pub open: Memo<bool>,
    /// `area`: `profile.drawerArea`.
    pub area: Memo<Rect>,
    /// `cutout`: `profile.drawerGeometry(progress).drawer`.
    pub cutout: Memo<Rect>,
    /// `mode`: `AllApps.mode(largeScreen, touchFirst)`.
    pub mode: Memo<Mode>,
    /// `metrics`: `AllApps.layout(...)`.
    pub metrics: Memo<Layout>,
    /// `vertical`: all apps comes in along x (the dock on the right).
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub vertical: Memo<bool>,
    /// `slop`: `dp(Drawer.TOUCH_SLOP_DP)`.
    pub slop: Memo<f64>,
    /// `items`: `Apps.build(DesktopEntries.applications)`.
    pub items: Memo<Vec<AppItem>>,
    /// `query`: the search field's text.
    pub query: Memo<String>,
    /// `folders`: `HomeItems.allAppsFolders()`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub folders: Memo<Vec<Resolved>>,
    /// `results`: `Apps.listEntries(items, folders, query, HomeItems.launched)`.
    pub results: Memo<Vec<GridEntry>>,
    /// `itemDrag`: an icon lifted from all apps on this screen is held, dragged or flies.
    pub item_drag: Memo<bool>,
    /// `pressable`: open and still, the list too, no icon dragged.
    pub pressable: Memo<bool>,
    /// `folderGrid`: `FolderPreview.maxPanelGrid(gridOption(...).columns, largeScreen)`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub folder_grid: Memo<PanelGrid>,
    /// `zonesAside`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub zones_aside: Memo<bool>,
    /// `hoverAllowed`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub hover_allowed: Memo<bool>,
    /// `hoveredKey`.
    pub hovered_key: Memo<String>,
    /// `pointerDown`.
    pub pointer_down: Prop<bool>,
    /// `pressedKey`: the cell's key under the press, "" for none.
    pub pressed_key: Prop<String>,
    /// `takenKey`: the cell whose press went to a long press or a drag.
    pub taken_key: Prop<String>,
    /// `currentIndex`: the cell the keyboard is on.
    pub current_index: Prop<i32>,
    /// `navigated`.
    pub navigated: Prop<bool>,
    /// `gridKeys`.
    pub grid_keys: Prop<bool>,
    /// `search`.
    pub search: Rc<SearchField>,
    /// `grid`.
    pub grid: GridView<GridEntry>,
    /// `headerZone`, `startZone`, `endZone`, `listZone`.
    pub header_zone: Rc<DrawerDragZone>,
    pub start_zone: Rc<DrawerDragZone>,
    pub end_zone: Rc<DrawerDragZone>,
    pub list_zone: Rc<DrawerDragZone>,
    /// The scroll bar.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub scroll_thumb: Rc<ScrollThumb>,
    /// `folderPanel` (host "allApps").
    pub folder_panel: Rc<FolderPanel>,
    /// `menu`.
    pub menu: Rc<AppMenu>,
    /// `tracker`.
    pub tracker: Rc<PressTracker>,
    shell: Shell,
    drawer: Weak<AppDrawer>,
    /// `pressPlayed`, `pressTouch`, `pressFrom`, `pressLast`, `pressOnPanel`, `panelPressItem`, `pressOnMenu`,
    /// `pressSwallowed`.
    press_played: Cell<bool>,
    press_touch: Prop<bool>,
    press_from: Cell<(f64, f64)>,
    press_last: Cell<(f64, f64)>,
    press_on_panel: Cell<bool>,
    panel_press_item: RefCell<String>,
    press_on_menu: Cell<bool>,
    press_swallowed: Prop<bool>,
    /// `touchRecently`, `hoverArmed`, `hoverAnchor`, `hoverAnchored`.
    touch_recently: Prop<bool>,
    hover_armed: Prop<bool>,
    hover_anchor: Cell<(f64, f64)>,
    hover_anchored: Cell<bool>,
    /// `played`: the zone a played finger went down in and whether it may only scroll the list.
    played: RefCell<Option<(Rc<DrawerDragZone>, bool)>>,
    /// What the grid's model follows (`results`).
    rows: Prop<Vec<GridEntry>>,
    /// The grid's delegates by their items.
    cells: RefCell<HashMap<ItemId, Rc<AppCell>>>,
    /// The clip to all apps' rounded cutout, the sheet in it.
    _clip: ClippingRectangle,
    sheet: Item,
    /// `sheet.armed`.
    sheet_armed: Cell<bool>,
    /// The sheet's `TapHandler`, on each zone beside the columns.
    side_taps: Vec<TapHandler>,
    /// The line under the header, the text of an empty list.
    _header_line: Rectangle,
    _empty_text: Text,
    /// The `MouseArea` that swallows presses while a folder is open.
    _blocker: Item,
    _blocker_pointer: PointHandler,
    /// `menuLayer`.
    menu_layer: Item,
    /// `windowHover`, `touchPoint`, `mousePoint`.
    window_hover: HoverHandler,
    touch_point: PointHandler,
    mouse_point: PointHandler,
    /// `publishLater`, `touchCooldown`.
    publish_later: Timer,
    touch_cooldown: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
}

/// A desktop entry as appsModel.js reads it.
fn logic_entry(entry: &AppEntry) -> DesktopEntry {
    let full = entry.entry();
    DesktopEntry {
        id: entry.id().to_owned(),
        name: entry.name().to_owned(),
        generic_name: full.generic_name.clone().unwrap_or_default(),
        keywords: full.keywords.clone(),
        no_display: full.no_display,
        icon: entry.icon().to_owned(),
    }
}

/// `Apps.dragItem(entry)` as the controller's item.
fn drag_item_of(entry: &GridEntry) -> Option<DragItem> {
    let item = apps_model::drag_item(Some(entry))?;
    Some(DragItem {
        id: item.id,
        kind: item.kind,
        app: item.app,
        name: item.name,
        items: item
            .items
            .into_iter()
            .map(|preview| PreviewItem {
                id: preview.id,
                kind: preview.kind.as_str().to_owned(),
                app: preview.app,
                icon_name: preview.icon_name,
                name: preview.name,
            })
            .collect(),
    })
}

/// A rectangle's top-left and size as `Qt.rect`.
fn rect_at(top_left: ItemPoint, width: f64, height: f64) -> Rect {
    Rect::new(f64::from(top_left.x), f64::from(top_left.y), width, height)
}

/// All apps' layout of a profile: the grid takes the whole width of the area, and on a screen wider than 16:9 the width of
/// a 16:9 screen of the same height, centred (`all_apps_layout::layout_for_screen`).
fn layout_of(profile: &ScreenProfile, mode: Mode, area: &Rect) -> Layout {
    let dp = |value: f64| profile.dp(value);
    all_apps_layout::layout_for_screen(&all_apps_layout::Input {
        mode,
        area_width: area.width,
        area_height: area.height,
        screen_width: profile.screen.width.get(),
        screen_height: profile.screen.height.get(),
        px_per_dp: Some(profile.px_per_dp.get()),
        dp: Some(&dp),
        touch_first: profile.touch_first.get(),
        dock_edge: if profile.dock_edge.get() == Edge::Bottom {
            DockEdge::Bottom
        } else {
            DockEdge::Right
        },
    })
}

impl DrawerContent {
    /// The content of a screen's window (`DrawerContent { drawer; profile; drawerState; progress }`); reset at once,
    /// with the module's requested query applied (`Component.onCompleted`).
    pub fn new(
        shell: &Shell,
        drawer: Weak<AppDrawer>,
        profile: Rc<ScreenProfile>,
    ) -> Rc<DrawerContent> {
        let content =
            Rc::new_cyclic(|this| DrawerContent::build(shell, drawer, profile, this.clone()));
        content.connect();
        // The model last: the delegates find the finished content.
        let model =
            hypertk::model::model_from_prop(&content.rows, |entry: &GridEntry| entry.key.clone());
        content.grid.model.set(Some(model));
        // Component.onCompleted: the window makes this when all apps is first asked for, so it is already coming in.
        content.reset();
        let requested = content
            .drawer
            .upgrade()
            .is_some_and(|drawer| !drawer.requested_query.get_untracked().is_empty());
        if requested {
            content.apply_requested_query();
        }
        content
    }

    fn build(
        shell: &Shell,
        drawer: Weak<AppDrawer>,
        profile: Rc<ScreenProfile>,
        this: Weak<DrawerContent>,
    ) -> DrawerContent {
        let theme = shell.theme.clone();
        let dc = shell.drag_controller.clone();
        let home_items = shell.home_items.clone();
        let folder_state = shell.folder_state.clone();
        let screen_name = profile.screen.name.clone();

        let item = Item::new();
        item.set_debug_name("DrawerContent");
        let drawer_state = Prop::new(DrawerState::Closed);
        let progress = Prop::new(0.0);
        let open = cloned!(drawer_state => Memo::new(move || matches!(
            drawer_state.get(),
            DrawerState::Opening | DrawerState::Open | DrawerState::Dragging
        )));
        let area = cloned!(profile => Memo::new(move || profile.drawer_area.get()));
        let cutout = cloned!(profile, progress => Memo::new(move || profile.drawer_geometry(progress.get()).drawer));
        let mode = cloned!(profile => Memo::new(move || {
            all_apps_layout::mode(profile.large_screen.get(), profile.touch_first.get())
        }));
        let metrics = cloned!(profile, mode, area => Memo::new(move || layout_of(&profile, mode.get(), &area.get())));
        let vertical = cloned!(metrics => Memo::new(move || metrics.with(|m| m.vertical)));
        let axis =
            cloned!(vertical => Memo::new(move || if vertical.get() { Axis::X } else { Axis::Y }));
        let slop = cloned!(profile => Memo::new(move || profile.dp(drawer::TOUCH_SLOP_DP)));

        let entries = shell.services.desktop_entries.clone();
        let items = Memo::new(move || {
            let entries: Vec<DesktopEntry> = entries
                .applications
                .with(|apps| apps.iter().map(logic_entry).collect());
            apps_model::build(&entries)
        });
        let search = SearchField::new(shell, profile.clone());
        let query = {
            let text = search.text.clone();
            Memo::new(move || text.get())
        };
        let folders = cloned!(home_items => Memo::new(move || home_items.all_apps_folders()));
        let results = cloned!(items, folders, query, home_items => Memo::new(move || {
            apps_model::list_entries(&items.get(), &folders.get(), &query.get(), &home_items.launched.get())
        }));
        let rows = Prop::new(Vec::new());
        rows.bind(cloned!(results => move || results.get()));

        let item_drag = cloned!(dc, screen_name => Memo::new(move || {
            dc.active.get()
                && dc.screen.get() == screen_name
                && dc.source.with(|source| source.as_ref().is_some_and(|s| s.host == Container::AllApps))
        }));

        // The grid; its model is set once the content is made.
        let grid: GridView<GridEntry> = {
            let weak = this.clone();
            GridView::new(move |delegate: &Delegate<GridEntry>| match weak.upgrade() {
                Some(content) => content.make_cell(delegate),
                None => Item::new(),
            })
        };
        grid.item.set_debug_name("DrawerContent.grid");
        grid.cell_width
            .bind(cloned!(metrics => move || metrics.with(|m| m.slot_width) as f32));
        grid.cell_height
            .bind(cloned!(metrics => move || metrics.with(|m| m.slot_height) as f32));
        grid.item.clip.set(true);
        grid.flickable
            .bounds_behavior
            .set(hypertk::BoundsBehavior::StopAtBounds);
        grid.key_navigation_enabled.set(false);
        // A mouse's click and drag is an icon's drag, not a scroll (AllAppsRecyclerView
        // .shouldIgnoreMouseClickAndDrag); the wheel, the touchpad's scrolling and fingers scroll.
        grid.flickable.drag_devices.set(DeviceSet::TOUCH);
        grid.flickable
            .flickable_direction
            .set(hypertk::FlickableDirection::Vertical);
        // bottomMargin: root.profile.dp(16): the list ends that far below its last row.
        grid.flickable
            .bottom_margin
            .bind(cloned!(profile => move || profile.dp(16.0) as f32));

        let header_zone = DrawerDragZone::new(shell, &screen_name, None);
        let start_zone = DrawerDragZone::new(shell, &screen_name, None);
        let end_zone = DrawerDragZone::new(shell, &screen_name, None);
        let list_zone = DrawerDragZone::new(shell, &screen_name, Some(grid.flickable.clone()));
        let tracker = PressTracker::new();
        tracker.slop.bind(cloned!(slop => move || slop.get()));

        let menu = AppMenu::new(shell, profile.clone());
        let folder_panel = FolderPanel::new(shell, profile.clone(), FolderHost::AllApps);

        let list_mode = list_zone.mode.clone();
        let moving = grid.flickable.moving.clone();
        // The press can show and act: all apps open and still, the list too, no icon dragged.
        let pressable = cloned!(drawer_state, moving, list_mode, item_drag => Memo::new(move || {
            drawer_state.get() == DrawerState::Open
                && !moving.get()
                && list_mode.get() != ZoneMode::Scroll
                && !item_drag.get()
        }));
        // The screen's folder grid, from its home screen grid (device_profiles.xml numFolderColumns/numFolderRows).
        let folder_grid = cloned!(profile => Memo::new(move || {
            let metrics = profile.metrics.get();
            let large = profile.large_screen.get();
            let option = home_grid::grid_option(metrics.width_dp, metrics.height_dp, large, profile.touch_first.get());
            folder_preview::max_panel_grid(option.columns, large)
        }));

        let pointer_down = Prop::new(false);
        let press_touch = Prop::new(false);
        let pressed_key = Prop::new(String::new());
        let press_swallowed = Prop::new(false);
        // The drag zones stand aside while an icon is lifted from here, while a pointer presses an icon (a drag past
        // the slop lifts it), and while a folder or an app's menu is open over all apps, as well as for the press that
        // closed one until it lifts (Launcher3's touch controllers do not intercept under a floating view of
        // TYPE_TOUCH_CONTROLLER_NO_INTERCEPT, and the press outside a folder only closes it).
        let zones_aside = {
            let (
                item_drag,
                pointer_down,
                press_touch,
                pressed_key,
                folder_open,
                menu_opened,
                swallowed,
            ) = (
                item_drag.clone(),
                pointer_down.clone(),
                press_touch.clone(),
                pressed_key.clone(),
                folder_panel.open.clone(),
                menu.opened.clone(),
                press_swallowed.clone(),
            );
            Memo::new(move || {
                item_drag.get()
                    || (pointer_down.get() && !press_touch.get() && !pressed_key.get().is_empty())
                    || folder_open.get()
                    || menu_opened.get()
                    || (pointer_down.get() && swallowed.get())
            })
        };

        let window_hover = HoverHandler::new(&item);
        window_hover.accepted_devices.set(DeviceSet::POINTER);
        let touch_recently = Prop::new(false);
        let hover_armed = Prop::new(false);
        let hover_allowed = {
            let (
                profile,
                armed,
                recently,
                hovered,
                state_prop,
                moving,
                dc,
                menu_opened,
                folder_open,
            ) = (
                profile.clone(),
                hover_armed.clone(),
                touch_recently.clone(),
                window_hover.hovered.clone(),
                drawer_state.clone(),
                moving.clone(),
                dc.clone(),
                menu.opened.clone(),
                folder_panel.open.clone(),
            );
            Memo::new(move || {
                !profile.touch_first.get()
                    && armed.get()
                    && !recently.get()
                    && hovered.get()
                    && state_prop.get() == DrawerState::Open
                    && !moving.get()
                    && !dc.active.get()
                    && !menu_opened.get()
                    && !folder_open.get()
            })
        };
        let hovered_key = {
            let (allowed, point, grid, results) = (
                hover_allowed.clone(),
                window_hover.point.clone(),
                grid.clone(),
                results.clone(),
            );
            Memo::new(move || {
                if !allowed.get() {
                    return String::new();
                }
                let at = point.get();
                key_at_in(&grid, &results, f64::from(at.x), f64::from(at.y))
            })
        };

        // The content, clipped to all apps' rounded cutout where it is fully open; it moves with the dock, so the
        // cutout's edge behind the dock is the content's own.
        let clip = ClippingRectangle::new();
        item.add_child(&clip);
        clip.x.bind(cloned!(area => move || area.get().x as f32));
        clip.y.bind(cloned!(area => move || area.get().y as f32));
        clip.width
            .bind(cloned!(area => move || area.get().width as f32));
        clip.height
            .bind(cloned!(area => move || area.get().height as f32));
        clip.radius
            .bind(cloned!(profile => move || profile.cutout_radius.get() as f32));
        clip.color.set(hypertk::core::geom::Color::TRANSPARENT);

        let sheet = Item::new();
        sheet.set_debug_name("DrawerContent.sheet");
        clip.add_child(&sheet);
        sheet.x.bind(cloned!(vertical, cutout, area => move || {
            if vertical.get() { (cutout.get().x - area.get().x) as f32 } else { 0.0 }
        }));
        sheet.y.bind(cloned!(vertical, cutout, area => move || {
            if vertical.get() { 0.0 } else { (cutout.get().y - area.get().y) as f32 }
        }));
        sheet
            .width
            .bind(cloned!(area => move || area.get().width as f32));
        sheet
            .height
            .bind(cloned!(area => move || area.get().height as f32));

        // The drags that close all apps towards the dock's edge: on the header (the search field and the space
        // around it) and the empty space beside the list, always; on the list, while it is at its top.
        for zone in [&header_zone, &start_zone, &end_zone, &list_zone] {
            zone.stand_aside
                .bind(cloned!(zones_aside => move || zones_aside.get()));
            zone.axis.bind(cloned!(axis => move || axis.get()));
            zone.slop.bind(cloned!(slop => move || slop.get()));
        }
        sheet.add_child(&header_zone.item);
        header_zone.item.width.bind({
            let width = sheet.width.clone();
            move || width.get()
        });
        header_zone
            .item
            .height
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_y) as f32));

        // While an icon is dragged on this screen the drop target bar stands at the top of the work area, over the
        // search field: the field gives way to it, fading as the bar comes in (DropTargetBar's
        // DEFAULT_DRAG_FADE_DURATION, 175 ms), as the home screen's search bar gives way in Launcher3.
        header_zone.item.add_child(&search.item);
        search
            .item
            .x
            .bind(cloned!(metrics => move || metrics.with(|m| m.header_x) as f32));
        search
            .item
            .y
            .bind(cloned!(metrics => move || metrics.with(|m| m.header_y) as f32));
        search
            .item
            .width
            .bind(cloned!(metrics => move || metrics.with(|m| m.header_width) as f32));
        search
            .item
            .height
            .bind(cloned!(metrics => move || metrics.with(|m| m.search_height) as f32));
        search
            .item
            .opacity
            .bind(cloned!(dc, screen_name => move || {
                if dc.screen.get() == screen_name
                    && matches!(dc.phase.get(), DragPhase::Dragging | DragPhase::Dropping)
                {
                    0.0
                } else {
                    1.0
                }
            }));
        let _ = search
            .item
            .opacity
            .behavior(Anim::duration_ms(SEARCH_FADE_MS));

        // A line under the header once the apps have scrolled below it, as wide as the grid's box.
        let header_line = Rectangle::new();
        sheet.add_child(&header_line);
        header_line
            .x
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_area_x) as f32));
        header_line.y.bind(cloned!(metrics, profile => move || {
            (metrics.with(|m| m.grid_y) - profile.dp(4.0)) as f32
        }));
        header_line
            .width
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_area_width) as f32));
        header_line.height.set(1.0);
        header_line
            .color
            .bind(cloned!(theme => move || theme.outline_variant.get()));
        {
            let content_y = grid.flickable.content_y.clone();
            header_line
                .opacity
                .bind(move || if content_y.get() > 1.0 { 1.0 } else { 0.0 });
        }
        let _ = header_line
            .opacity
            .behavior(Anim::duration_ms(LINE_FADE_MS));

        sheet.add_child(&start_zone.item);
        start_zone
            .item
            .y
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_y) as f32));
        start_zone
            .item
            .width
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_x) as f32));
        {
            let (height, y) = (sheet.height.clone(), start_zone.item.y.clone());
            start_zone.item.height.bind(move || height.get() - y.get());
        }
        sheet.add_child(&end_zone.item);
        end_zone.item.x.bind(cloned!(metrics => move || {
            metrics.with(|m| m.grid_x + m.grid_width) as f32
        }));
        end_zone
            .item
            .y
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_y) as f32));
        {
            let (width, x) = (sheet.width.clone(), end_zone.item.x.clone());
            end_zone
                .item
                .width
                .bind(move || 0.0_f32.max(width.get() - x.get()));
            let (height, y) = (sheet.height.clone(), end_zone.item.y.clone());
            end_zone.item.height.bind(move || height.get() - y.get());
        }
        sheet.add_child(&list_zone.item);
        list_zone
            .item
            .x
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_x) as f32));
        list_zone
            .item
            .y
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_y) as f32));
        list_zone
            .item
            .width
            .bind(cloned!(metrics => move || metrics.with(|m| m.grid_width) as f32));
        {
            let (height, y) = (sheet.height.clone(), list_zone.item.y.clone());
            list_zone.item.height.bind(move || height.get() - y.get());
        }
        list_zone.item.add_child(&grid.item);
        grid.item.anchors().fill(Some(&list_zone.item));
        // Reached by touch and by pointer, only while all apps is open and still: while it comes in, goes or is
        // dragged the list does not scroll, and a drag of all apps never turns into a scroll on the way. While an
        // icon is lifted from here the list stands still: a Flickable would take the finger from the drag once it
        // went past its threshold along the list; under an open folder or menu it stands still too.
        {
            let (drawer_state, item_drag, folder_open, menu_opened) = (
                drawer_state.clone(),
                item_drag.clone(),
                folder_panel.open.clone(),
                menu.opened.clone(),
            );
            grid.flickable.interactive.bind(move || {
                drawer_state.get() == DrawerState::Open
                    && !item_drag.get()
                    && !folder_open.get()
                    && !menu_opened.get()
            });
        }

        let empty_text = icon::text(shell);
        sheet.add_child(&empty_text);
        empty_text
            .anchors()
            .horizontal_center(Some(sheet.horizontal_center()));
        {
            let (grid_y, profile) = (list_zone.item.y.clone(), profile.clone());
            empty_text
                .y
                .bind(move || grid_y.get() + profile.dp(48.0) as f32);
        }
        empty_text
            .visible
            .bind(cloned!(results => move || results.with(Vec::is_empty)));
        {
            let (width, metrics) = (sheet.width.clone(), metrics.clone());
            empty_text
                .width
                .bind(move || width.get() - 2.0 * metrics.with(|m| m.padding) as f32);
        }
        empty_text.horizontal_alignment.set(HAlign::Center);
        // Qt's `Text.Wrap` is `WrapAtWordBoundaryOrAnywhere`: a long query without spaces wraps inside the word.
        empty_text.wrap_mode.set(Wrap::WordOrAnywhere);
        empty_text.text.bind(cloned!(query => move || {
            let query = query.get();
            if query.is_empty() {
                "No apps".to_owned()
            } else {
                format!("No apps match \"{query}\"")
            }
        }));
        empty_text
            .color
            .bind(cloned!(theme => move || theme.surface_variant_text.get()));
        empty_text
            .font_size
            .bind(cloned!(profile => move || icon::pixel_size(profile.dp(16.0))));

        // The scroll bar: no letter, all apps is ordered by age here, not by name, so its letters would jump about
        // (Launcher3's fast scroller shows the section letters of its alphabetical list).
        let scroll_thumb = ScrollThumb::new(shell, profile.clone(), grid.flickable.clone());
        sheet.add_child(&scroll_thumb.item);
        {
            // At the right edge of the grid's box: the sheet's right edge less the room the box leaves on the right.
            let (width, thumb_width) = (sheet.width.clone(), scroll_thumb.item.width.clone());
            let metrics = metrics.clone();
            scroll_thumb.item.x.bind(move || {
                let right_room = metrics
                    .with(|m| m.content.x + m.content.width - (m.grid_area_x + m.grid_area_width));
                width.get() - right_room as f32 - thumb_width.get()
            });
            let y = list_zone.item.y.clone();
            scroll_thumb.item.y.bind(move || y.get());
            let height = list_zone.item.height.clone();
            scroll_thumb.item.height.bind(move || height.get());
        }
        scroll_thumb.letter.set(String::new());

        // On a large screen, a tap on the empty sides closes all apps, as one beside Launcher3's sheet does; on a
        // phone the grid reaches nearly to the sides and a stray tap there must not.
        let side_taps: Vec<TapHandler> = [&header_zone, &start_zone, &end_zone]
            .into_iter()
            .map(|zone| {
                let tap = TapHandler::new(&zone.item);
                tap.accepted_buttons.set(Buttons(u32::MAX));
                tap.long_press_threshold
                    .set(Some(Duration::from_millis(TAP_LONG_PRESS_MS)));
                tap
            })
            .collect();

        // While a folder is open, presses on all apps are the folder's: inside the panel its own, outside they close
        // it (Folder's touch outside) and reach nothing below. So does the press that closed it, to its end.
        let blocker = Item::new();
        blocker.set_debug_name("DrawerContent.blocker");
        item.add_child(&blocker);
        blocker.x.bind(cloned!(area => move || area.get().x as f32));
        blocker.y.bind(cloned!(area => move || area.get().y as f32));
        blocker
            .width
            .bind(cloned!(area => move || area.get().width as f32));
        blocker
            .height
            .bind(cloned!(area => move || area.get().height as f32));
        let blocker_pointer = PointHandler::new(&blocker);
        blocker_pointer.exclusive.set(true);
        blocker_pointer.accepted_buttons.set(Buttons(u32::MAX));
        {
            let (open, down, swallowed, dc) = (
                folder_panel.open.clone(),
                pointer_down.clone(),
                press_swallowed.clone(),
                dc.clone(),
            );
            blocker_pointer
                .enabled
                .bind(move || open.get() || (down.get() && swallowed.get() && !dc.active.get()));
        }

        // A folder of all apps, open over the list (Widgets/FolderPanel.qml); in the screen's px, as this item is.
        item.add_child(&folder_panel.item);
        folder_panel.item.anchors().fill(Some(&item));
        folder_panel
            .folder_id
            .bind(cloned!(folder_state, screen_name => move || {
                if folder_state.is_open_on(&screen_name, Some(FolderHost::AllApps)) {
                    folder_state.folder_id.get()
                } else {
                    String::new()
                }
            }));
        folder_panel
            .anchor_rect
            .bind(cloned!(folder_state => move || folder_state.anchor_rect.get()));
        folder_panel.area.bind(cloned!(area => move || area.get()));
        folder_panel
            .icon_size
            .bind(cloned!(metrics => move || metrics.with(|m| m.icon_size)));
        folder_panel
            .cell_width
            .bind(cloned!(metrics => move || metrics.with(|m| m.cell_width)));
        folder_panel
            .cell_height
            .bind(cloned!(metrics => move || metrics.with(|m| m.cell_height)));
        folder_panel
            .label_lines
            .bind(cloned!(metrics => move || metrics.with(|m| m.label_lines) as u32));
        folder_panel
            .max_columns
            .bind(cloned!(folder_grid => move || folder_grid.with(|g| g.columns)));
        folder_panel
            .max_rows
            .bind(cloned!(folder_grid => move || folder_grid.with(|g| g.rows)));
        folder_panel
            .hover_enabled
            .bind(cloned!(profile, hover_armed, touch_recently => move || {
                !profile.touch_first.get() && hover_armed.get() && !touch_recently.get()
            }));

        // The menu of an app, over everything in all apps (its folder too), in all apps' area.
        let menu_layer = Item::new();
        menu_layer.set_debug_name("DrawerContent.menuLayer");
        item.add_child(&menu_layer);
        menu_layer
            .x
            .bind(cloned!(area => move || area.get().x as f32));
        menu_layer
            .y
            .bind(cloned!(area => move || area.get().y as f32));
        menu_layer
            .width
            .bind(cloned!(area => move || area.get().width as f32));
        menu_layer
            .height
            .bind(cloned!(area => move || area.get().height as f32));
        menu_layer.add_child(&menu.item);
        menu.item.anchors().fill(Some(&menu_layer));

        // The window-level pointer, over everything and only watching (passive handlers that never stop a press from
        // reaching the cells, the list, the zones or the menu). A finger and a pointer have a handler each.
        let touch_layer = Item::new();
        touch_layer.set_debug_name("DrawerContent.touchPoint");
        item.add_child(&touch_layer);
        touch_layer.anchors().fill(Some(&item));
        let touch_point = PointHandler::new(&touch_layer);
        touch_point
            .accepted_devices
            .set(DeviceSet::of(DeviceClass::TouchScreen) | DeviceSet::of(DeviceClass::Stylus));
        let mouse_layer = Item::new();
        mouse_layer.set_debug_name("DrawerContent.mousePoint");
        item.add_child(&mouse_layer);
        mouse_layer.anchors().fill(Some(&item));
        let mouse_point = PointHandler::new(&mouse_layer);
        mouse_point.accepted_devices.set(DeviceSet::POINTER);
        mouse_point
            .accepted_buttons
            .set(Buttons::default().with(Button::Primary));

        let publish_later = Timer::with_interval(Duration::from_millis(PUBLISH_MS));
        let touch_cooldown = Timer::with_interval(Duration::from_millis(TOUCH_COOLDOWN_MS));

        DrawerContent {
            item,
            profile,
            drawer_state,
            progress,
            screen_name,
            open,
            area,
            cutout,
            mode,
            metrics,
            vertical,
            slop,
            items,
            query,
            folders,
            results,
            item_drag,
            pressable,
            folder_grid,
            zones_aside,
            hover_allowed,
            hovered_key,
            pointer_down,
            pressed_key,
            taken_key: Prop::new(String::new()),
            current_index: Prop::new(0),
            navigated: Prop::new(false),
            grid_keys: Prop::new(false),
            search,
            grid,
            header_zone,
            start_zone,
            end_zone,
            list_zone,
            scroll_thumb,
            folder_panel,
            menu,
            tracker,
            shell: shell.clone(),
            drawer,
            press_played: Cell::new(false),
            press_touch,
            press_from: Cell::new((0.0, 0.0)),
            press_last: Cell::new((0.0, 0.0)),
            press_on_panel: Cell::new(false),
            panel_press_item: RefCell::new(String::new()),
            press_on_menu: Cell::new(false),
            press_swallowed,
            touch_recently,
            hover_armed,
            hover_anchor: Cell::new((0.0, 0.0)),
            hover_anchored: Cell::new(false),
            played: RefCell::new(None),
            rows,
            cells: RefCell::new(HashMap::new()),
            _clip: clip,
            sheet,
            sheet_armed: Cell::new(false),
            side_taps,
            _header_line: header_line,
            _empty_text: empty_text,
            _blocker: blocker,
            _blocker_pointer: blocker_pointer,
            menu_layer,
            window_hover,
            touch_point,
            mouse_point,
            publish_later,
            touch_cooldown,
            subscriptions: RefCell::new(Vec::new()),
        }
    }

    /// The handlers of the finished content (the QML's `on...Changed`, `Connections` and the handlers' signals).
    fn connect(self: &Rc<Self>) {
        let mut subscriptions: Vec<Subscription> = Vec::new();
        macro_rules! on {
            ($signal:expr, |$content:ident, $value:pat_param| $body:expr) => {{
                let weak = Rc::downgrade(self);
                subscriptions.push($signal.connect(move |$value| {
                    if let Some($content) = weak.upgrade() {
                        $body;
                    }
                }));
            }};
        }
        macro_rules! changed {
            ($prop:expr, |$content:ident, $value:pat_param| $body:expr) => {{
                let weak = Rc::downgrade(self);
                subscriptions.push($prop.on_change(move |$value| {
                    if let Some($content) = weak.upgrade() {
                        $body;
                    }
                }));
            }};
        }
        // Each time all apps comes in again, also when it is called back while still closing.
        changed!(self.open, |content, &open| if open {
            content.reset()
        });
        changed!(self.query, |content, _| content.query_changed());
        // A press that is shown goes back when the list scrolls or all apps moves (View.onTouchEvent's cancel when the
        // parent intercepts); one that lifted an icon is the drag's.
        changed!(self.pressable, |content, &pressable| if !pressable
            && !content.item_drag.get_untracked()
            && content.tracker.pressed.get_untracked()
        {
            content.tracker.cancel()
        });
        changed!(self.results, |content, _| content.publish_later.restart());
        changed!(self.drawer_state, |content, _| content
            .publish_later
            .restart());
        changed!(
            self.cutout,
            |content, _| if content.drawer_state.get_untracked() == DrawerState::Dragging {
                content.publish_later.restart()
            }
        );
        changed!(self.grid.flickable.content_y, |content, _| content
            .publish_later
            .restart());
        on!(self.publish_later.triggered, |content, ()| content
            .publish_all_apps());
        on!(self.touch_cooldown.triggered, |content, ()| content
            .touch_recently
            .set(false));

        // Keys that reach here past the focused item: the folder's name field gives up Escape (its edit is taken back).
        {
            let weak = Rc::downgrade(self);
            subscriptions.push(self.item.on_key(move |event| {
                let Some(content) = weak.upgrade() else {
                    return false;
                };
                is_press(event)
                    && content.folder_panel.open.get_untracked()
                    && content.folder_panel.handle_key(event)
            }));
        }
        {
            let weak = Rc::downgrade(self);
            self.search.on_key_pressed(Rc::new(move |event| {
                weak.upgrade()
                    .is_some_and(|content| content.handle_key(event))
            }));
        }

        // The tracker: a played finger's tap starts the app or opens the folder (a real tap is the cell's
        // TapHandler's); a finger rested 375 ms on a cell (CheckLongPressHelper) lifts its icon where the finger is
        // now, an app with its popup.
        on!(
            self.tracker.tap,
            |content, &(x, y)| if content.press_played.get() {
                content.play_tap(x, y)
            }
        );
        on!(self.tracker.long_press, |content, _| {
            let key = content.pressed_key.get_untracked();
            if !key.is_empty()
                && content.pointer_down.get_untracked()
                && content.pressable.get_untracked()
            {
                let (x, y) = content.press_last.get();
                content.begin_item_drag(&key, x, y, true, true);
            }
        });

        // Connections { target: DragController }
        on!(
            self.shell.drag_controller.drag_started,
            |content, screen| {
                let from_here = content.shell.drag_controller.source.with(|source| {
                    source
                        .as_ref()
                        .is_some_and(|s| s.host == Container::AllApps)
                });
                if *screen == content.screen_name && from_here {
                    content.menu.close();
                }
            }
        );
        on!(
            self.shell.drag_controller.ended,
            |content, screen| if *screen == content.screen_name {
                content.publish_later.restart()
            }
        );

        // The folder's name field gave the keyboard up: it goes back to the search field.
        changed!(
            self.folder_panel.name_field.active_focus(),
            |content, &focused| if !focused && content.open.get_untracked() {
                content.search.focus_input()
            }
        );
        // Connections { target: root.drawer; onQueryRequested }
        if let Some(drawer) = self.drawer.upgrade() {
            on!(
                drawer.query_requested,
                |content, ()| if content.open.get_untracked() {
                    content.apply_requested_query()
                }
            );
        }
        // A finger played by IPC in all apps (HYPER_SHELL_DEV=1, ShellState.drawerPointerPlayed), on the same path as a
        // real one.
        on!(
            self.shell.shell_state.drawer_pointer_played,
            |content, played| content.pointer_played(played)
        );

        // The folder panel and the menu.
        on!(self.folder_panel.launch, |content, item_id| content
            .launch_folder_item(item_id));
        on!(
            self.folder_panel.long_pressed,
            |content, (item_id, _, _, rect)| {
                let (x, y) = content.press_last.get();
                content.begin_folder_item_drag(item_id, x, y, *rect, true, true);
            }
        );
        on!(self.folder_panel.close_requested, |content, ()| content
            .shell
            .folder_state
            .close());
        on!(self.menu.launched, |content, ()| content
            .shell
            .shell_state
            .close_all());

        // The sheet's TapHandler (on the zones beside the columns): whether a tap that began while all apps was open
        // may close it (Launcher3 closes on an up outside the sheet only when it is not opening).
        for (tap, zone) in self.side_taps.iter().zip([
            self.header_zone.clone(),
            self.start_zone.clone(),
            self.end_zone.clone(),
        ]) {
            changed!(tap.pressed, |content, &pressed| if pressed {
                content.sheet_armed.set(
                    content.drawer_state.get_untracked() == DrawerState::Open
                        && !content.shell.drag_controller.active.get_untracked()
                        && !content.press_swallowed.get_untracked(),
                )
            });
            let zone = Rc::downgrade(&zone);
            on!(
                tap.tapped,
                |content, event| if let Some(zone) = zone.upgrade() {
                    let x = f64::from(zone.item.x.get_untracked() + event.position.x);
                    content.side_tapped(x);
                }
            );
        }

        // windowHover: hover arms once the pointer has moved since all apps opened, since it came in or since a finger
        // touched (hoverAnchor: where it was first seen then).
        changed!(self.window_hover.hovered, |content, &hovered| if !hovered {
            content.hover_armed.set(false);
            content.hover_anchored.set(false);
        });
        changed!(self.window_hover.point, |content, &at| content
            .hover_moved(f64::from(at.x), f64::from(at.y)));

        // touchPoint and mousePoint. HyperWM turns a finger resting half a second into a right click, cancelling the
        // touch first: its `cancellongpress` dispatcher keeps every touch on all apps (a long press and its drag are
        // the shell's).
        on!(self.touch_point.pressed, |content, point| {
            content
                .shell
                .services
                .hyperwm
                .dispatch(CANCEL_LONG_PRESS_DISPATCH);
            let at = point.window_position;
            content.pointer_press(f64::from(at.x), f64::from(at.y), now_ms(), true, false);
        });
        on!(self.mouse_point.pressed, |content, point| {
            let at = point.window_position;
            content.pointer_press(f64::from(at.x), f64::from(at.y), now_ms(), false, false);
        });
        for handler in [&self.touch_point, &self.mouse_point] {
            on!(
                handler.moved,
                |content, point| if !content.press_played.get() {
                    let at = point.window_position;
                    content.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            );
            on!(
                handler.released,
                |content, point| if content.pointer_down.get_untracked()
                    && !content.press_played.get()
                {
                    let at = point.window_position;
                    content.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
                }
            );
            on!(
                handler.canceled,
                |content, ()| if content.pointer_down.get_untracked() && !content.press_played.get()
                {
                    content.pointer_cancel()
                }
            );
        }
        *self.subscriptions.borrow_mut() = subscriptions;
    }

    /// The grid's delegate: an `AppCell` for a row, bound to the content.
    fn make_cell(self: &Rc<Self>, delegate: &Delegate<GridEntry>) -> Item {
        let cell = AppCell::new(
            &self.shell,
            self.profile.clone(),
            delegate.data.get_untracked(),
            delegate.index.get_untracked() as i32,
            self.metrics.get_untracked(),
        );
        cell.entry
            .bind(cloned!(delegate => move || delegate.data.get()));
        cell.index
            .bind(cloned!(delegate => move || delegate.index.get() as i32));
        cell.metrics.bind({
            let metrics = self.metrics.clone();
            move || metrics.get()
        });
        {
            let (menu_opened, folder_open) =
                (self.menu.opened.clone(), self.folder_panel.open.clone());
            cell.blocked
                .bind(move || menu_opened.get() || folder_open.get());
        }
        {
            let pressable = self.pressable.clone();
            cell.pressable.bind(move || pressable.get());
        }
        {
            let (taken, key) = (self.taken_key.clone(), cell.key.clone());
            cell.taken.bind(move || taken.get() == key.get());
        }
        {
            let (shown, pressed, key) = (
                self.tracker.press_shown.clone(),
                self.pressed_key.clone(),
                cell.key.clone(),
            );
            cell.press_shown
                .bind(move || shown.get() && pressed.get() == key.get());
        }
        {
            let (hovered, key) = (self.hovered_key.clone(), cell.key.clone());
            cell.hover_shown.bind(move || hovered.get() == key.get());
        }
        {
            let (current, index, navigated, query) = (
                self.current_index.clone(),
                cell.index.clone(),
                self.navigated.clone(),
                self.query.clone(),
            );
            cell.current.bind(move || {
                current.get() == index.get() && (navigated.get() || !query.get().is_empty())
            });
        }
        let cell_id = {
            let entry = cell.entry.clone();
            Memo::new(move || {
                entry.with(|e| {
                    if e.entry_type == EntryType::Folder {
                        e.folder_id.clone()
                    } else {
                        e.id().to_owned()
                    }
                })
            })
        };
        {
            let (dc, screen, folder, id) = (
                self.shell.drag_controller.clone(),
                self.screen_name.clone(),
                cell.is_folder.clone(),
                cell_id.clone(),
            );
            cell.icon_visible.bind(move || {
                if folder.get() {
                    !dc.hides_item(&screen, &id.get())
                } else {
                    !dc.hides_app(&screen, &id.get())
                }
            });
        }
        {
            let (dc, screen, id) = (
                self.shell.drag_controller.clone(),
                self.screen_name.clone(),
                cell_id,
            );
            cell.accepting.bind(move || {
                dc.screen.get() == screen
                    && dc.target.with(|target| target.kind() == "allApps")
                    && dc.accepting_item.get() == id.get()
            });
        }
        let scope = cell.item.scope();
        {
            let (weak, entry) = (Rc::downgrade(self), cell.entry.clone());
            scope.add(cell.launched.connect(move |()| {
                if let Some(content) = weak.upgrade() {
                    content.launch(&entry.get_untracked());
                }
            }));
        }
        {
            let (weak, index) = (Rc::downgrade(self), cell.index.clone());
            scope.add(cell.menu_requested.connect(move |()| {
                if let Some(content) = weak.upgrade() {
                    let index = index.get_untracked();
                    content.current_index.set(index);
                    content.open_menu(index, false);
                }
            }));
        }
        let id = cell.item.id();
        {
            let weak = Rc::downgrade(self);
            scope.on_drop(move || {
                if let Some(content) = weak.upgrade()
                    && let Ok(mut cells) = content.cells.try_borrow_mut()
                {
                    cells.remove(&id);
                }
            });
        }
        let item = cell.item.clone();
        self.cells.borrow_mut().insert(id, cell);
        item
    }

    /// The delegate of row `index`, when it is made (`grid.itemAtIndex(index)`).
    fn cell_at_index(&self, index: i32) -> Option<Rc<AppCell>> {
        if index < 0 {
            return None;
        }
        let item = self.grid.item_at_index(index as usize)?;
        self.cells.borrow().get(&item.id()).cloned()
    }

    /// `close()`: `ShellState.closeAppDrawer(screen)`.
    pub fn close(&self) {
        self.shell.shell_state.close_app_drawer(&self.screen_name);
    }

    /// `launch(item)`: an app starts (and all apps closes); a folder opens.
    pub fn launch(&self, entry: &GridEntry) {
        if entry.entry_type == EntryType::Folder {
            self.open_folder(&entry.key);
            return;
        }
        match self.shell.home_items.entry_of(entry.id()) {
            Some(app) => {
                log::info!("app drawer: launching {}", app.id());
                self.shell.home_items.launch(&app, None, &self.screen_name);
            }
            None => log::warn!(
                "app drawer: {} is not a known desktop entry; nothing starts",
                entry.id()
            ),
        }
        self.shell.shell_state.close_all();
    }

    /// `indexOfKey(key)`: -1 for "" or a key not in the results.
    pub fn index_of_key(&self, key: &str) -> i32 {
        if key.is_empty() {
            return -1;
        }
        self.results.with(|results| {
            results
                .iter()
                .position(|entry| entry.key == key)
                .map_or(-1, |index| index as i32)
        })
    }

    /// `iconRectOf(index)`: the cell's icon in the screen's px, `None` when its delegate is not made.
    pub fn icon_rect_of(&self, index: i32) -> Option<Rect> {
        let cell = self.cell_at_index(index)?;
        let icon = cell.icon_rect.get_untracked();
        let top_left = cell
            .item
            .map_to_item(ItemPoint::new(icon.x as f32, icon.y as f32), None);
        Some(rect_at(top_left, icon.width, icon.height))
    }

    /// `keyAt(x, y, contentY)`: the cell's key at a screen point, "" for none (tracks the list's scroll).
    pub fn key_at(&self, x: f64, y: f64) -> String {
        key_at_in(&self.grid, &self.results, x, y)
    }

    /// `openMenu(index, fromKeyboard)`: an app's menu next to its cell (none for a folder).
    pub fn open_menu(&self, index: i32, from_keyboard: bool) {
        let entry = self.results.with(|results| {
            usize::try_from(index)
                .ok()
                .and_then(|i| results.get(i).cloned())
        });
        let Some(entry) = entry else {
            return;
        };
        let Some(cell) = self.cell_at_index(index) else {
            return;
        };
        if entry.entry_type == EntryType::Folder {
            return;
        }
        let top_left = cell
            .item
            .map_to_item(ItemPoint::ZERO, Some(&self.menu_layer));
        self.menu.open(
            entry.item.clone(),
            rect_at(
                top_left,
                f64::from(cell.item.width.get_untracked()),
                f64::from(cell.item.height.get_untracked()),
            ),
            from_keyboard,
        );
    }

    /// `openFolder(key)`: `FolderState.open(screen, folderId, "allApps", its icon or the area's centre)`.
    pub fn open_folder(&self, key: &str) {
        let index = self.index_of_key(key);
        let entry = self.results.with(|results| {
            usize::try_from(index)
                .ok()
                .and_then(|i| results.get(i).cloned())
        });
        let Some(entry) = entry else {
            return;
        };
        if entry.entry_type != EntryType::Folder {
            return;
        }
        self.menu.close();
        let area = self.area.get_untracked();
        let rect = self.icon_rect_of(index).unwrap_or(Rect::new(
            area.x + area.width / 2.0,
            area.y + area.height / 2.0,
            0.0,
            0.0,
        ));
        self.shell.folder_state.open(
            &self.screen_name,
            &entry.folder_id,
            FolderHost::AllApps,
            rect,
        );
    }

    /// `launchFolderItem(itemId)`: an app of the open folder starts; all apps closes.
    pub fn launch_folder_item(&self, item_id: &str) {
        let home_items = &self.shell.home_items;
        let entry = match home_items.item(item_id) {
            Some(ModelItem::App { app }) => home_items.entry_of(&app),
            _ => None,
        };
        let Some(entry) = entry else {
            return;
        };
        home_items.launch(&entry, None, &self.screen_name);
        self.shell.shell_state.close_all();
    }

    /// `appOf(appId)`: the app an item of a folder stands for, as an `AppItem` (for its menu).
    pub fn app_of(&self, app_id: &str) -> Option<AppItem> {
        let key = self.shell.home_items.key_of(app_id);
        let found = self.items.with(|items| {
            items
                .iter()
                .find(|item| item.id == app_id || item.id.to_lowercase() == key)
                .cloned()
        });
        if found.is_some() {
            return found;
        }
        let entry = self.shell.home_items.entry_of(app_id)?;
        Some(AppItem {
            id: entry.id().to_owned(),
            name: entry.name().to_owned(),
            entry: Some(logic_entry(&entry)),
            ..AppItem::default()
        })
    }

    /// `beginItemDrag(key, x, y, touch, withPopup)`: the cell's icon lifts (an app with its popup when `with_popup`);
    /// whether the drag began.
    pub fn begin_item_drag(
        &self,
        key: &str,
        x: f64,
        y: f64,
        touch: bool,
        with_popup: bool,
    ) -> bool {
        let index = self.index_of_key(key);
        let entry = self.results.with(|results| {
            usize::try_from(index)
                .ok()
                .and_then(|i| results.get(i).cloned())
        });
        let icon = self.icon_rect_of(index);
        let (Some(entry), Some(icon)) = (entry, icon) else {
            return false;
        };
        if self.drawer_state.get_untracked() != DrawerState::Open {
            return false;
        }
        let popup = with_popup && entry.entry_type == EntryType::App;
        let source = Source {
            output: self.screen_name.clone(),
            index: Some(i64::from(index)),
            rect: Some(icon),
            ..Source::new(Container::AllApps, Container::AllApps)
        };
        self.publish_all_apps();
        let Some(item) = drag_item_of(&entry) else {
            return false;
        };
        if !self.shell.drag_controller.begin(
            &self.screen_name,
            item,
            source,
            x,
            y,
            icon.x - x,
            icon.y - y,
            self.metrics.get_untracked().icon_size,
            touch,
            popup,
        ) {
            return false;
        }
        self.taken_key.set(key.to_owned());
        self.stand_played_zone_aside();
        if popup {
            self.current_index.set(index);
            self.open_menu(index, false);
        }
        true
    }

    /// `beginFolderItemDrag(itemId, x, y, iconRect, touch, withPopup)`: an app of the open folder lifts.
    pub fn begin_folder_item_drag(
        &self,
        item_id: &str,
        x: f64,
        y: f64,
        icon_rect: Rect,
        touch: bool,
        with_popup: bool,
    ) -> bool {
        let Some(ModelItem::App { app: app_id }) = self.shell.home_items.item(item_id) else {
            return false;
        };
        let app = self.app_of(&app_id);
        let index = self.folder_panel.shown.with(|shown| {
            shown
                .iter()
                .position(|entry| entry.id == item_id)
                .map_or(-1, |index| index as i32)
        });
        let source = Source {
            output: self.screen_name.clone(),
            folder_id: self.folder_panel.folder_id.get_untracked(),
            index: Some(i64::from(index)),
            rect: Some(icon_rect),
            ..Source::new(Container::Folder, Container::AllApps)
        };
        let item = DragItem {
            id: item_id.to_owned(),
            kind: Kind::App,
            app: app_id.clone(),
            name: app
                .as_ref()
                .map_or_else(|| app_id.clone(), |app| app.name.clone()),
            items: Vec::new(),
        };
        if !self.shell.drag_controller.begin(
            &self.screen_name,
            item,
            source,
            x,
            y,
            icon_rect.x - x,
            icon_rect.y - y,
            self.folder_panel.icon_size.get_untracked(),
            touch,
            with_popup,
        ) {
            return false;
        }
        self.folder_panel.pointer_cancel();
        if with_popup && let Some(app) = app {
            // Next to the app's cell in the panel, as next to a cell of the list.
            let cell = if index >= 0 {
                self.folder_panel
                    .to_screen(self.folder_panel.slot_rect(index))
            } else {
                icon_rect
            };
            let top_left = self
                .menu_layer
                .map_from_item(ItemPoint::new(cell.x as f32, cell.y as f32), None);
            self.menu
                .open(app, rect_at(top_left, cell.width, cell.height), false);
        }
        true
    }

    /// `standPlayedZoneAside()`: a played finger's zone gives up the drag it may have begun (the icon has it now).
    fn stand_played_zone_aside(&self) {
        let Some((zone, _)) = self.played.borrow_mut().take() else {
            return;
        };
        zone.cancel_swipe();
        zone.mode.set(ZoneMode::None);
    }

    /// `pointerPress(x, y, t, touch, played)`: the screen's logical px, t in ms (`core::now_ms`).
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, touch: bool, played: bool) {
        if self.pointer_down.get_untracked() {
            self.pointer_cancel();
        }
        self.pointer_down.set(true);
        self.press_played.set(played);
        self.press_touch.set(touch);
        self.press_from.set((x, y));
        self.press_last.set((x, y));
        self.press_on_panel.set(false);
        self.panel_press_item.borrow_mut().clear();
        self.press_on_menu.set(false);
        self.taken_key.set(String::new());
        self.pressed_key.set(String::new());
        *self.played.borrow_mut() = None;
        if touch {
            self.touch_recently.set(true);
            self.hover_armed.set(false);
            self.hover_anchored.set(false);
            self.touch_cooldown.restart();
        }
        // A press beside a drag that goes on (another finger) is nobody's.
        let dragging = self.shell.drag_controller.active.get_untracked();
        let folder_open = self.folder_panel.open.get_untracked();
        self.press_swallowed.set(dragging || folder_open);
        if dragging {
            return;
        }
        if folder_open {
            // Inside the panel the press is the folder's; outside, it closes the folder (Folder's touch outside) and
            // goes no further.
            let on_panel = self.folder_panel.pointer_press(x, y, t, touch);
            self.press_on_panel.set(on_panel);
            if on_panel {
                *self.panel_press_item.borrow_mut() = self.folder_panel.cell_at(x, y);
            }
            return;
        }
        if self.menu.opened.get_untracked() {
            // A real press goes to the menu itself (a press outside closes it); a played one is a tap there on release.
            self.press_on_menu.set(played);
            self.press_swallowed.set(true);
            return;
        }
        self.pressed_key.set(if self.pressable.get_untracked() {
            self.key_at(x, y)
        } else {
            String::new()
        });
        self.tracker.press(x, y, t, touch);
        if played {
            let zone = self.zone_at(x, y);
            if let Some((zone, list_only)) = &zone {
                zone.pointer_press(x, y, t, *list_only);
            }
            *self.played.borrow_mut() = zone;
        }
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        if !self.pointer_down.get_untracked() {
            return;
        }
        self.press_last.set((x, y));
        if self.item_drag.get_untracked() {
            self.shell.drag_controller.move_to(x, y, t);
            return;
        }
        if self.shell.drag_controller.active.get_untracked() {
            return;
        }
        let (from_x, from_y) = self.press_from.get();
        let slop = self.slop.get_untracked();
        if self.press_on_panel.get() {
            self.folder_panel.pointer_move(x, y, t);
            let item = self.panel_press_item.borrow().clone();
            if !self.press_touch.get_untracked()
                && !item.is_empty()
                && apps_model::starts_mouse_drag(from_x, from_y, x, y, slop)
            {
                let index = self.folder_panel.shown.with(|shown| {
                    shown
                        .iter()
                        .position(|entry| entry.id == item)
                        .map_or(-1, |index| index as i32)
                });
                if index >= 0 {
                    let icon = self
                        .folder_panel
                        .to_screen(self.folder_panel.icon_rect_of(index));
                    self.begin_folder_item_drag(&item, x, y, icon, false, false);
                }
            }
            return;
        }
        if self.press_swallowed.get_untracked() {
            return;
        }
        self.tracker.move_to(x, y, t);
        let pressed = self.pressed_key.get_untracked();
        if !self.press_touch.get_untracked()
            && !pressed.is_empty()
            && self.taken_key.get_untracked().is_empty()
            && apps_model::starts_mouse_drag(from_x, from_y, x, y, slop)
            && self.begin_item_drag(&pressed, x, y, false, false)
        {
            return;
        }
        let zone = self.played.borrow().as_ref().map(|(zone, _)| zone.clone());
        if let Some(zone) = zone {
            zone.pointer_move(x, y, t);
        }
    }

    /// `pointerRelease(x, y, t)`.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        if !self.pointer_down.get_untracked() {
            return;
        }
        self.pointer_down.set(false);
        self.press_last.set((x, y));
        if self.item_drag.get_untracked() {
            self.tracker.cancel();
            self.shell.drag_controller.release(x, y, t);
            return;
        }
        if self.press_on_panel.get() {
            self.folder_panel.pointer_release(x, y, t);
            return;
        }
        if self.press_on_menu.get() {
            if (x, y) == self.press_from.get() {
                let point = self
                    .menu_layer
                    .map_from_item(ItemPoint::new(x as f32, y as f32), None);
                self.menu.play_tap(f64::from(point.x), f64::from(point.y));
            }
            return;
        }
        if self.press_swallowed.get_untracked() {
            return;
        }
        let zone = self.played.borrow_mut().take();
        if let Some((zone, _)) = zone {
            zone.pointer_release(x, y, t);
        }
        // A played tap (the tracker's tap) starts the app or opens the folder; a real one is the cell's TapHandler's.
        self.tracker.release(x, y, t);
    }

    /// `pointerCancel()`.
    pub fn pointer_cancel(&self) {
        if !self.pointer_down.get_untracked() {
            return;
        }
        self.pointer_down.set(false);
        if self.item_drag.get_untracked() {
            self.shell.drag_controller.cancel();
        }
        if self.press_on_panel.get() {
            self.folder_panel.pointer_cancel();
        }
        self.tracker.cancel();
        let zone = self.played.borrow_mut().take();
        if let Some((zone, _)) = zone {
            let (x, y) = self.press_last.get();
            zone.pointer_release(x, y, now_ms());
        }
    }

    /// `onDrawerPointerPlayed(screen, surface, phase, x, y)`.
    fn pointer_played(&self, played: &PlayedPointer) {
        if played.screen != self.screen_name || played.surface != "drawer" {
            return;
        }
        match played.phase {
            PointerPhase::Press => self.pointer_press(played.x, played.y, now_ms(), true, true),
            PointerPhase::Move => self.pointer_move(played.x, played.y, now_ms()),
            PointerPhase::Cancel => self.pointer_cancel(),
            PointerPhase::Release => self.pointer_release(played.x, played.y, now_ms()),
        }
    }

    /// `publishAllApps()`: the visible cells as the drop zone `allApps` while all apps is open or held, else removed.
    pub fn publish_all_apps(&self) {
        let dc = &self.shell.drag_controller;
        if !matches!(
            self.drawer_state.get_untracked(),
            DrawerState::Open | DrawerState::Dragging
        ) {
            dc.publish_zone(&self.screen_name, Zone::AllApps(None));
            return;
        }
        let metrics = self.metrics.get_untracked();
        let results = self.results.get_untracked();
        let grid_height = f64::from(self.grid.item.height.get_untracked());
        let range = apps_model::visible_range(
            f64::from(self.grid.flickable.content_y.get_untracked()),
            0.0,
            grid_height,
            f64::from(self.grid.cell_height.get_untracked()),
            metrics.columns,
            results.len() as i32,
        );
        let view = self.grid.item.map_to_item(ItemPoint::ZERO, None);
        let mut cells = Vec::new();
        for index in range.first..=range.last {
            let Some(cell) = self.cell_at_index(index as i32) else {
                continue;
            };
            let Some(entry) = results.get(index as usize) else {
                continue;
            };
            let top_left = cell.item.map_to_item(ItemPoint::ZERO, None);
            let icon = cell.icon_rect.get_untracked();
            let center = cell.item.map_to_item(
                ItemPoint::new(
                    (icon.x + icon.width / 2.0) as f32,
                    (icon.y + icon.height / 2.0) as f32,
                ),
                None,
            );
            // A cell whose icon is scrolled out of the list's view is not a target.
            let center_y = f64::from(center.y);
            if center_y < f64::from(view.y) || center_y > f64::from(view.y) + grid_height {
                continue;
            }
            cells.push(apps_model::zone_cell(
                entry,
                rect_at(
                    top_left,
                    f64::from(cell.item.width.get_untracked()),
                    f64::from(cell.item.height.get_untracked()),
                ),
                Point::new(f64::from(center.x), center_y),
            ));
        }
        dc.publish_zone(
            &self.screen_name,
            Zone::AllApps(Some(AllAppsZone {
                rect: self.cutout.get_untracked(),
                icon_size: Some(metrics.icon_size),
                cells,
            })),
        );
    }

    /// `moveTo(key)`: the keyboard's cell moves (`AllApps.move`), the grid shows it.
    pub fn move_to(&self, key: Key) {
        let count = self.results.with(Vec::len) as i32;
        if count == 0 {
            return;
        }
        let metrics = self.metrics.get_untracked();
        let rows = 1.0_f64
            .max((f64::from(self.grid.item.height.get_untracked()) / metrics.slot_height).floor());
        let index = all_apps_layout::move_key(
            self.current_index.get_untracked(),
            key,
            metrics.columns,
            count,
            rows as i32 - 1,
        );
        self.current_index.set(index);
        self.navigated.set(true);
        self.grid
            .position_view_at_index(index.max(0) as usize, PositionMode::Contain);
    }

    /// `handleKey(event)`: whether the key was all apps' (`event.accepted`).
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        if !is_press(event) {
            return false;
        }
        if self.uninstall_key(event.keysym) {
            return true;
        }
        if self.folder_panel.open.get_untracked() {
            // The open folder has the keys; the others go on to the search field (and typing closes the folder).
            return self.folder_panel.handle_key(event);
        }
        if self.menu.opened.get_untracked() {
            if !self.menu.handle_key(event) {
                self.menu.close();
                return false;
            }
            return true;
        }
        self.grid_key(event.keysym, event.modifiers.shift())
    }

    /// A key played by the dev hook `appdrawer key` on a window without a `wl_surface` to name in a `KeyEvent` (the
    /// embedded shell's windows are HyperWM's elements): the keys `handle_key` answers itself, without the open folder
    /// or menu, which take the event. Whether the key was taken; `None` while a folder or a menu has the keys.
    pub fn handle_played_keysym(&self, keysym: Keysym) -> Option<bool> {
        if self.uninstall_key(keysym) {
            return Some(true);
        }
        if self.folder_panel.open.get_untracked() || self.menu.opened.get_untracked() {
            return None;
        }
        Some(self.grid_key(keysym, false))
    }

    /// The uninstall dialog stands over all apps (Modules/Home) while all apps keeps the keyboard: it answers Escape
    /// and Enter, and takes every other key from the search field. Whether the dialog stands on this screen (and so
    /// took the key).
    fn uninstall_key(&self, keysym: Keysym) -> bool {
        let dc = &self.shell.drag_controller;
        let uninstalling = dc.pending_uninstall.with(|pending| {
            pending
                .as_ref()
                .is_some_and(|pending| pending.screen == self.screen_name)
        });
        if !uninstalling {
            return false;
        }
        if keysym == Keysym::ESCAPE {
            dc.confirm_uninstall(false);
        } else if keysym == Keysym::RETURN || keysym == Keysym::KP_ENTER {
            dc.confirm_uninstall(true);
        }
        true
    }

    /// The keys of the grid and the search (`Keys.onPressed` of the content): Escape, Enter, the arrows, the pages, Tab,
    /// Menu and Shift+F10.
    fn grid_key(&self, keysym: Keysym, shift: bool) -> bool {
        let text_empty = self.search.text.get_untracked().is_empty();
        let grid_keys = self.grid_keys.get_untracked();
        match keysym {
            Keysym::ESCAPE => self.close(),
            Keysym::RETURN | Keysym::KP_ENTER => {
                if !self.query.get_untracked().is_empty() || self.navigated.get_untracked() {
                    let index = self.current_index.get_untracked();
                    let entry = self.results.with(|results| {
                        usize::try_from(index)
                            .ok()
                            .and_then(|i| results.get(i).cloned())
                    });
                    if let Some(entry) = entry {
                        self.launch(&entry);
                    }
                }
            }
            Keysym::DOWN => {
                self.grid_keys.set(true);
                self.move_to(Key::Down);
            }
            Keysym::UP => {
                self.grid_keys.set(true);
                self.move_to(Key::Up);
            }
            Keysym::PAGE_DOWN => self.move_to(Key::PageDown),
            Keysym::PAGE_UP => self.move_to(Key::PageUp),
            Keysym::LEFT => {
                if text_empty || grid_keys {
                    self.move_to(Key::Left);
                } else {
                    return false;
                }
            }
            Keysym::RIGHT => {
                if text_empty || grid_keys {
                    self.move_to(Key::Right);
                } else {
                    return false;
                }
            }
            Keysym::TAB => {
                self.grid_keys.set(true);
                self.move_to(Key::Right);
            }
            Keysym::ISO_LEFT_TAB => {
                self.grid_keys.set(true);
                self.move_to(Key::Left);
            }
            Keysym::MENU => {
                self.navigated.set(true);
                self.open_menu(self.current_index.get_untracked(), true);
            }
            F10 if shift => {
                self.navigated.set(true);
                self.open_menu(self.current_index.get_untracked(), true);
            }
            _ => return false,
        }
        true
    }

    /// `applyRequestedQuery()`.
    pub fn apply_requested_query(&self) {
        let Some(drawer) = self.drawer.upgrade() else {
            return;
        };
        self.search.text.set(drawer.requested_query.get_untracked());
        drawer.requested_query.set(String::new());
    }

    /// `reset()`: a fresh search at the top of the list, the keyboard in the search field.
    pub fn reset(&self) {
        self.search.text.set(String::new());
        self.current_index.set(0);
        self.navigated.set(false);
        self.grid_keys.set(false);
        self.menu.close();
        self.position_at_beginning();
        self.search.focus_input();
        self.hover_armed.set(false);
        self.hover_anchored.set(false);
    }

    /// `grid.positionViewAtBeginning()`.
    fn position_at_beginning(&self) {
        self.grid.flickable.cancel_flick();
        self.grid.flickable.content_y.set(0.0);
    }

    /// `onQueryChanged`.
    fn query_changed(&self) {
        self.current_index.set(0);
        self.grid_keys.set(false);
        self.position_at_beginning();
        self.menu.close();
        let folder_state = &self.shell.folder_state;
        if folder_state.is_open_on(&self.screen_name, Some(FolderHost::AllApps)) {
            folder_state.close();
        }
    }

    /// The sheet's `onTapped` at `x` in the sheet's coordinates.
    fn side_tapped(&self, x: f64) {
        let (start, end) = self.columns();
        let empty = x < start || x > end;
        if self.sheet_armed.get() && self.mode.get_untracked() != Mode::Phone && empty {
            self.close();
        }
        self.sheet_armed.set(false);
    }

    /// `sheet.columnStart`, `sheet.columnEnd`: the columns the apps stand in, where taps do not close all apps.
    fn columns(&self) -> (f64, f64) {
        let m = self.metrics.get_untracked();
        (
            m.header_x.min(m.grid_x),
            (m.header_x + m.header_width).max(m.grid_x + m.grid_width),
        )
    }

    /// `windowHover.onPointChanged`.
    fn hover_moved(&self, x: f64, y: f64) {
        if !self.window_hover.hovered.get_untracked() {
            return;
        }
        if !self.hover_anchored.get() || self.touch_recently.get_untracked() {
            self.hover_anchor.set((x, y));
            self.hover_anchored.set(true);
        } else if !self.hover_armed.get_untracked() {
            let (ax, ay) = self.hover_anchor.get();
            if (x - ax).hypot(y - ay) > 1.0 {
                self.hover_armed.set(true);
            }
        }
    }

    /// `zoneAt(x, y)`: the drag zone under a played finger and whether it may only scroll the list.
    pub fn zone_at(&self, x: f64, y: f64) -> Option<(Rc<DrawerDragZone>, bool)> {
        [
            &self.list_zone,
            &self.end_zone,
            &self.start_zone,
            &self.header_zone,
        ]
        .into_iter()
        .find(|zone| zone.contains(x, y))
        .map(|zone| (zone.clone(), !zone.takes_drags.get_untracked()))
    }

    /// `playTap(x, y)`: a played tap: the app there starts (the folder opens); on a large screen the empty sides close.
    pub fn play_tap(&self, x: f64, y: f64) {
        if let Some(cell) = self.cell_at(x, y) {
            if cell.pressable.get_untracked() && !cell.taken.get_untracked() {
                self.launch(&cell.entry.get_untracked());
            }
            return;
        }
        let on_sheet = self
            .sheet
            .map_from_item(ItemPoint::new(x as f32, y as f32), None);
        let (start, end) = self.columns();
        let sheet_x = f64::from(on_sheet.x);
        if self.mode.get_untracked() != Mode::Phone && (sheet_x < start || sheet_x > end) {
            self.close();
        }
    }

    /// The made cell at a screen point (`grid.itemAt` of the point in the grid's content).
    fn cell_at(&self, x: f64, y: f64) -> Option<Rc<AppCell>> {
        let index = index_at_in(&self.grid, x, y)?;
        self.cell_at_index(index as i32)
    }
}

/// The grid's index at a screen point, `None` outside the grid or past the last cell (tracks the scroll).
fn index_at_in(grid: &GridView<GridEntry>, x: f64, y: f64) -> Option<usize> {
    let point = grid
        .item
        .map_from_item(ItemPoint::new(x as f32, y as f32), None);
    if !grid.item.contains(point) {
        return None;
    }
    let index = grid.index_at(ItemPoint::new(
        point.x + grid.flickable.content_x.get(),
        point.y + grid.flickable.content_y.get(),
    ))?;
    grid.item_at_index(index)?;
    Some(index)
}

/// `keyAt(x, y, contentY)` of a grid and its results.
fn key_at_in(grid: &GridView<GridEntry>, results: &Memo<Vec<GridEntry>>, x: f64, y: f64) -> String {
    index_at_in(grid, x, y)
        .and_then(|index| results.with(|results| results.get(index).map(|entry| entry.key.clone())))
        .unwrap_or_default()
}

impl Drop for DrawerContent {
    /// `Component.onDestruction: DragController.publishZone(screenName, "allApps", null)`.
    fn drop(&mut self) {
        self.shell
            .drag_controller
            .publish_zone(&self.screen_name, Zone::AllApps(None));
    }
}

#[cfg(test)]
mod tests;
