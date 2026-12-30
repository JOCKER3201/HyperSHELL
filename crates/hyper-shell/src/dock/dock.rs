// Ported from hyper-shell (Apache-2.0):
//   Modules/Dock/Dock.qml
// See LICENSES/Apache-2.0.txt.
//
// The dock follows DankMaterialShell's dock, copyright (c) 2025 Avenge Media LLC, MIT license
// (LICENSES/MIT-DankMaterialShell.txt), and ports Launcher3's taskbar and hotseat (AOSP android17-qpr2-release).
//
// PORT: the entries are `DockEntry`s over the toplevels adapter's `WindowSnapshot`s; the drag of items goes through the
// drag controller (Core/DragController.qml, docs/SHELL-P3.md); the window-level `PointHandler`'s cancel versus
// release is told by HyperTK's handler directly (no `Qt.callLater` settling needed when the handler reports a cancel).
// The handlers the QML puts on an item over the whole dock (a passive `PointHandler`, a `DragHandler` that takes over
// from the buttons) sit on the dock's own item, the buttons' ancestor: HyperTK's dispatch lets an ancestor's
// `DragHandler` take a gesture from a descendant past its threshold, as QML's `grabPermissions` let the sibling above
// do, and a passive handler of an ancestor sees every press under it. `ScriptModel { objectProp: "key" }` is a model
// from a prop keyed by the entries' `key`. The `DragHandler`'s press and current points in the screen's coordinates
// (`centroid.scenePressPosition`, `scenePosition`) are its centroid mapped to the window, less its translation for the
// press. The dock's drag is a `TouchDragHandler` (Widgets/TouchDragHandler.qml) on that item: its `lifted` and
// `cancelled` tell the finger's lift from a cancelled touch.
//
// Owner: shell-wallpaper-dock; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::{DockZone, Source, Target};
use hyper_shell_logic::core::drawer::{self, Axis, Swipe};
use hyper_shell_logic::core::home_items::{Container, Kind};
use hyper_shell_logic::core::profile;
use hyper_shell_logic::dock::dock_model::{self, PlaceInput, Placement, Slots, ZoneInput};
use hyper_shell_logic::geometry::Rect;
use hypertk::anim::Easing;
use hypertk::core::geom::Point;
use hypertk::handlers::{DragAxisConfig, PointEvent};
use hypertk::input::{DeviceClass, DeviceSet};
use hypertk::model::model_from_prop;
use hypertk::{
    Anim, BoundsBehavior, Delegate, Flickable, FlickableDirection, Item, ItemId, Memo,
    PointHandler, Prop, Repeater, Signal,
};

use crate::context::{Shell, ShellContext};
use crate::core::drag_controller::{DragController, DragItem, DragPhase, Zone};
use crate::core::now_ms;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::{DockEntry, PlayedPointer, PointerPhase};
use crate::dock::dock_button::{DockAction, DockButton};
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::widgets::drop_outline::DropOutline;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::press_tracker::PressTracker;
use crate::widgets::touch_drag_handler::TouchDragHandler;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The key of the all apps button in `pressedKey`.
const ALL_APPS_KEY: &str = "allApps";
/// The key of the overview's button.
const OVERVIEW_KEY: &str = "overview";
/// The key of home's button.
const HOME_KEY: &str = "home";

/// What `entryAt` finds: one of the three buttons (`{ header: true, key, button }`) or an entry (`{ entry, index,
/// button }`).
#[derive(Clone)]
enum Hit {
    Header {
        key: &'static str,
        button: Rc<DockButton>,
    },
    Entry {
        entry: DockEntry,
        index: usize,
        button: Rc<DockButton>,
    },
}

impl Hit {
    fn button(&self) -> &Rc<DockButton> {
        match self {
            Hit::Header { button, .. } | Hit::Entry { button, .. } => button,
        }
    }

    /// `hit.header ? hit.key : hit.entry.key`.
    fn key(&self) -> String {
        match self {
            Hit::Header { key, .. } => (*key).to_owned(),
            Hit::Entry { entry, .. } => entry.key.clone(),
        }
    }
}

/// The dock's content on its strip in the frame, in a column on the right or a row at the bottom: the buttons for all
/// apps, for the overview and for home (none in tablet mode: all apps, the overview and home come with gestures there), then the dock's items (HomeItems) and the other apps with windows,
/// centred along the edge on the work area. Dragged away from its edge by a finger or a pen it leads all apps
/// (ShellState's drawer drag); its items' long press asks for their menu (the home overlay's, P3) and lifts them (the
/// drag controller); a played finger (`ShellState.drawerPointerPlayed` with surface "dock") takes the same path.
#[allow(dead_code)] // Contract members that later phases read; the list's parts and the outline are kept with the dock.
pub struct Dock {
    /// The item; the frame sets its geometry to `geometry.dock` and shifts it by the stash.
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `vertical`: the dock is on the right (the frame binds it).
    pub vertical: Prop<bool>,
    /// `screenName`.
    pub screen_name: String,
    /// `iconSize`.
    pub icon_size: Memo<f64>,
    /// `spacing`.
    pub spacing: Memo<f64>,
    /// `slot`: `iconSize + spacing`.
    pub slot: Memo<f64>,
    /// `padding`: how far the icons stand from the dock's window-side edge across the strip: `lead + margin`
    /// (`profile::dock_icon_offset`).
    pub padding: Memo<f64>,
    /// The clear space after the icons on the screen-edge side (`profile::dock_icon_margin`); the running line sits in
    /// it.
    pub margin: Memo<f64>,
    /// `tablet`: `Inputs.tabletMode`.
    pub tablet: Memo<bool>,
    /// `buttons`: 0 in tablet mode, else 3 (all apps, the overview and home).
    pub buttons: Memo<i32>,
    /// `apps`: `DockModel.build(HomeItems.dock(), toplevels, HomeItems.keyOf, tablet)`.
    pub apps: Memo<Vec<DockEntry>>,
    /// `pinnedCount`.
    pub pinned_count: Memo<usize>,
    /// `layout`: `DockModel.layoutSlots(...)`.
    pub layout: Memo<Slots>,
    /// `placement`: `placeFor(layout.total)`.
    pub placement: Memo<Placement>,
    /// `appsRequested`: the all apps button.
    pub apps_requested: Signal<()>,
    /// `overviewRequested`: the overview button.
    pub overview_requested: Signal<()>,
    /// `homeRequested`: home's button.
    pub home_requested: Signal<()>,
    this: Weak<Dock>,
    shell: Weak<ShellContext>,
    drag_controller: Rc<DragController>,
    /// `dragHere`: the drag of an icon on this screen.
    drag_here: Memo<bool>,
    /// `itemDrag`: the dragged icon was lifted from this dock (the dock feeds its finger).
    item_drag: Memo<bool>,
    /// `roomIndex`.
    room_index: Memo<i32>,
    /// `dockZone`, published as the zone "dock".
    dock_zone: Memo<DockZone>,
    /// `swipe`: re-created whenever its axis or slop changes (a JS binding makes a new object).
    swipe: RefCell<Swipe>,
    swipe_params: Memo<(Axis, f64)>,
    /// `dragging`: a drag of the dock moves all apps (the list does not scroll until the finger lifts).
    dragging: Prop<bool>,
    /// `pressedKey`: the entry under the press ("allApps", "overview" and "home" for the buttons, "" for none).
    pressed_key: Prop<String>,
    /// `pointerOnItem`: a pointer pressed on a pinned item (its drag moves the item, not all apps).
    pointer_on_item: Prop<bool>,
    /// `pressTouch`.
    press_touch: Cell<bool>,
    /// `lastPoint`: the last point of the press, screen px.
    last_point: Cell<(f64, f64)>,
    /// CheckLongPressHelper and View's tap timeout for the dock's items.
    tracker: Rc<PressTracker>,
    list: Flickable,
    all_apps: Rc<DockButton>,
    overview: Rc<DockButton>,
    home: Rc<DockButton>,
    /// The repeater's model (`ScriptModel { values: root.apps; objectProp: "key" }`).
    rows: Prop<Vec<DockEntry>>,
    repeater: Repeater<DockEntry>,
    delegates: RefCell<HashMap<ItemId, Rc<DockButton>>>,
    outline: Rc<DropOutline>,
    pointer: PointHandler,
    /// The drag of the dock across its edge (all apps).
    drag: Rc<TouchDragHandler>,
}

/// CellLayout's REORDER_ANIMATION_DURATION with the QML's OutCubic.
fn reorder_anim() -> Anim {
    Anim::duration_ms(drag_motion::REORDER_ANIMATION_MS as u64).easing(Easing::OutCubic)
}

impl Dock {
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Rc<Dock> {
        let dock = Rc::new_cyclic(|this: &Weak<Dock>| Dock::build(shell, profile, this.clone()));
        dock.connect();
        dock
    }

    fn build(shell: &Shell, profile: Rc<ScreenProfile>, this: Weak<Dock>) -> Dock {
        let item = Item::new();
        item.set_debug_name("Dock");
        let root = item.downgrade();
        let vertical = Prop::new(false);
        let screen_name = profile.screen.name.clone();
        let drag_controller = shell.drag_controller.clone();
        let home_items = shell.home_items.clone();

        let icon_size = cloned!(profile => Memo::new(move || profile.dock_icon_size.get()));
        let spacing = cloned!(profile => Memo::new(move || profile.dock_spacing.get()));
        let slot =
            cloned!(icon_size, spacing => Memo::new(move || icon_size.get() + spacing.get()));
        // Across the strip the icons stand so that the space between them and the windows equals the space between them
        // and the screen's edge, the frame's band included: the strip adds the band on its window side (the lead) and
        // the icons are centred in what the lead leaves. While all apps carries the dock away from the edge the lead
        // shrinks to nothing and the icons are centred in the strip. The line that marks an app with windows sits in
        // the space left after the icon.
        let lead = cloned!(profile, shell, screen_name => Memo::new(move || {
            let progress = shell
                .shell_state
                .drawer_progress
                .with(|progress| progress.get(&screen_name).copied().unwrap_or(0.0));
            profile.dock_band.get() * (1.0 - progress.clamp(0.0, 1.0))
        }));
        let margin = cloned!(profile, icon_size, lead => Memo::new(move || {
            profile::dock_icon_margin(profile.dock_thickness.get(), icon_size.get(), lead.get())
        }));
        let padding = cloned!(profile, icon_size, lead => Memo::new(move || {
            profile::dock_icon_offset(profile.dock_thickness.get(), icon_size.get(), lead.get())
        }));
        // A convertible folded into a tablet: the dock shows its items only.
        let inputs = shell.inputs.clone();
        let tablet = Memo::new(move || inputs.tablet_mode.get());
        // The buttons before the items: all apps, the overview and home, none in tablet mode.
        let buttons = cloned!(tablet => Memo::new(move || if tablet.get() { 0 } else { 3 }));
        // HomeItems.model is read here so that the binding follows every change of the items.
        let toplevels = shell.services.toplevels.clone();
        let apps = cloned!(home_items, tablet => Memo::new(move || {
            let items: Vec<_> = home_items
                .model
                .with(|_| home_items.dock().into_iter().map(Some).collect());
            let windows = toplevels.snapshot();
            let key_of = |app_id: &str| home_items.key_of(app_id);
            dock_model::build(&items, &windows, Some(&key_of), tablet.get())
        }));
        let pinned_count =
            cloned!(apps => Memo::new(move || apps.with(|apps| dock_model::pinned_count(apps))));

        // The drag of an icon on this screen, and whether it was lifted from this dock.
        let drag_here = cloned!(drag_controller, screen_name => Memo::new(move || {
            drag_controller.active.get() && drag_controller.screen.with(|on| *on == screen_name)
        }));
        let item_drag = cloned!(drag_controller, drag_here => Memo::new(move || {
            drag_here.get()
                && drag_controller
                    .source
                    .with(|source| source.as_ref().is_some_and(|source| source.host == Container::Dock))
        }));
        // The pinned entry being dragged out of the dock, -1 for an icon from elsewhere (a dock folder's app too).
        let dragged_index = cloned!(drag_controller, drag_here, apps, pinned_count => Memo::new(move || {
            if !drag_here.get() {
                return -1;
            }
            let from_dock = drag_controller
                .source
                .with(|source| source.as_ref().is_some_and(|source| source.container == Container::Dock));
            if !from_dock {
                return -1;
            }
            let Some(id) = drag_controller
                .item
                .with(|item| item.as_ref().map(|item| item.id.clone()))
                .filter(|id| !id.is_empty())
            else {
                return -1;
            };
            let pinned = pinned_count.get();
            apps.with(|apps| {
                apps.iter()
                    .take(pinned)
                    .position(|app| app.id == id)
                    .map_or(-1, |index| index as i32)
            })
        }));
        // The drop's place while an icon is held over the dock and a drop would insert it (not fold it onto an item).
        let room_index = cloned!(drag_controller, drag_here => Memo::new(move || {
            if !drag_here.get() || drag_controller.phase.get() != DragPhase::Dragging {
                return -1;
            }
            drag_controller.target.with(|target| match target {
                Target::Dock { index, folder, .. } if !*folder => *index as i32,
                _ => -1,
            })
        }));
        let layout = cloned!(apps, pinned_count, dragged_index, room_index => Memo::new(move || {
            dock_model::layout_slots(
                apps.with(Vec::len) as i32,
                pinned_count.get() as i32,
                dragged_index.get(),
                room_index.get(),
            )
        }));
        let place_for = cloned!(vertical, profile, icon_size, spacing, buttons => Rc::new(move |count: i32| {
            dock_model::place(&PlaceInput {
                vertical: vertical.get(),
                lead: profile.dock_band.get(),
                strip: profile.dock_rect.get(),
                span: profile.work_area.get(),
                icon_size: icon_size.get(),
                spacing: spacing.get(),
                apps: count,
                buttons: Some(buttons.get()),
            })
        }));
        // Placed on the strip where the dock rests; with room made for an icon from elsewhere it has one slot more.
        let placement = cloned!(place_for, layout => Memo::new(move || place_for(layout.with(|layout| layout.total))));
        // At rest (no room): where the zone's slots are, so that the room does not move the targets under the finger.
        let rest_placement =
            cloned!(place_for, apps => Memo::new(move || place_for(apps.with(Vec::len) as i32)));
        // Once the dragged icon is in the dock: where a drop lands.
        let drop_placement = cloned!(place_for, apps, drag_here, dragged_index => Memo::new(move || {
            let extra = i32::from(drag_here.get() && dragged_index.get() < 0);
            place_for(apps.with(Vec::len) as i32 + extra)
        }));

        // A finger or a pointer dragging the dock: across the dock's edge, in the screen's coordinates.
        let swipe_params = cloned!(vertical, profile => Memo::new(move || {
            (
                if vertical.get() { Axis::X } else { Axis::Y },
                profile.dp(drawer::TOUCH_SLOP_DP),
            )
        }));
        let (axis, slop) = swipe_params.get_untracked();
        let swipe = RefCell::new(drawer::create_swipe(axis, slop));

        let tracker = PressTracker::new();
        tracker
            .slop
            .bind(cloned!(profile => move || profile.dp(drag_motion::TOUCH_SLOP_DP)));

        // The list takes the whole strip across, so that the lines of the apps with windows are not clipped, and only
        // the room for the content along it, which scrolls when it is longer.
        let list = Flickable::new();
        list.set_debug_name("Dock.list");
        let list_item = list.item.downgrade();
        let dragging = Prop::new(false);
        list.x
            .bind(cloned!(vertical, placement, profile => move || {
                if vertical.get() {
                    0.0
                } else {
                    (placement.with(|p| p.content.x) - profile.dock_rect.with(|r| r.x)) as f32
                }
            }));
        list.y
            .bind(cloned!(vertical, placement, profile => move || {
                if vertical.get() {
                    (placement.with(|p| p.content.y) - profile.dock_rect.with(|r| r.y)) as f32
                } else {
                    0.0
                }
            }));
        list.width
            .bind(cloned!(vertical, placement, root => move || {
                if vertical.get() {
                    root.upgrade().map_or(0.0, |root| root.width.get())
                } else {
                    placement.with(|p| p.content.width) as f32
                }
            }));
        list.height
            .bind(cloned!(vertical, placement, root => move || {
                if vertical.get() {
                    placement.with(|p| p.content.height) as f32
                } else {
                    root.upgrade().map_or(0.0, |root| root.height.get())
                }
            }));
        let content_length = cloned!(icon_size, spacing, layout, buttons => Memo::new(move || {
            dock_model::content_length(
                icon_size.get(),
                spacing.get(),
                layout.with(|layout| layout.total),
                Some(buttons.get()),
            )
        }));
        list.content_width
            .bind(cloned!(vertical, list_item, content_length => move || {
                if vertical.get() {
                    list_item.upgrade().map_or(0.0, |list| list.width.get())
                } else {
                    content_length.get() as f32
                }
            }));
        list.content_height
            .bind(cloned!(vertical, list_item, content_length => move || {
                if vertical.get() {
                    content_length.get() as f32
                } else {
                    list_item.upgrade().map_or(0.0, |list| list.height.get())
                }
            }));
        list.flickable_direction.bind(cloned!(vertical => move || {
            if vertical.get() {
                FlickableDirection::Vertical
            } else {
                FlickableDirection::Horizontal
            }
        }));
        list.clip.set(true);
        // A finger flicks it; a mouse scrolls it with the wheel (a drag is a touch's).
        list.drag_devices.set(DeviceSet::TOUCH);
        // Neither while the dock moves all apps nor while an icon is lifted: a Flickable would take the finger.
        list.interactive
            .bind(cloned!(placement, dragging, drag_here => move || {
                placement.with(|p| p.overflow) && !dragging.get() && !drag_here.get()
            }));
        list.bounds_behavior.set(BoundsBehavior::StopAtBounds);
        let _ = list.x.behavior(reorder_anim());
        let _ = list.y.behavior(reorder_anim());
        let _ = list.width.behavior(reorder_anim());
        let _ = list.height.behavior(reorder_anim());
        item.add_child(&list);

        let content_x = list.content_x.clone();
        let content_y = list.content_y.clone();
        let scroll = cloned!(vertical, content_x, content_y => Memo::new(move || {
            f64::from(if vertical.get() { content_y.get() } else { content_x.get() })
        }));

        let pressed_key = Prop::new(String::new());
        let press_shown = tracker.press_shown.clone();
        let header_button = |action: DockAction, key: &'static str, place: i32| -> Rc<DockButton> {
            let button = DockButton::new(shell, profile.clone());
            button.action.set(action);
            let along = f64::from(place);
            button
                .item
                .x
                .bind(cloned!(vertical, padding, slot => move || {
                    (if vertical.get() { padding.get() } else { along * slot.get() }) as f32
                }));
            button
                .item
                .y
                .bind(cloned!(vertical, padding, slot => move || {
                    (if vertical.get() { along * slot.get() } else { padding.get() }) as f32
                }));
            button
                .item
                .width
                .bind(cloned!(icon_size => move || icon_size.get() as f32));
            button
                .item
                .height
                .bind(cloned!(icon_size => move || icon_size.get() as f32));
            // All apps: `buttons > 0`; the overview: `buttons > 1`; home: `buttons > 2`.
            button
                .item
                .visible
                .bind(cloned!(buttons => move || buttons.get() > place));
            button
                .vertical
                .bind(cloned!(vertical => move || vertical.get()));
            button.padding.bind(cloned!(margin => move || margin.get()));
            button
                .pressed
                .bind(cloned!(press_shown, pressed_key => move || {
                    press_shown.get() && pressed_key.with(|pressed| pressed == key)
                }));
            list.add_content(&button.item);
            button
        };
        let all_apps = header_button(DockAction::AllApps, ALL_APPS_KEY, 0);
        // The overview's button, after the one for all apps: it opens the overview on this screen, or goes back to the
        // desk while it is open (Android's recents key).
        let overview = header_button(DockAction::Overview, OVERVIEW_KEY, 1);
        // Home's button, after the overview's: the shell comes over the windows on this screen, or the windows come back
        // while it is home (ShellState.toggleHome; Android's home key in Launcher3's taskbar).
        let home = header_button(DockAction::Home, HOME_KEY, 2);

        // Each entry stands in its slot (dockModel.js layoutSlots) and moves to a new one in CellLayout's
        // REORDER_ANIMATION_DURATION.
        let rows = cloned!(apps => Prop::bound(move || apps.get()));
        let weak_shell = Rc::downgrade(shell);
        let repeater = cloned!(this => Repeater::new(move |delegate: &Delegate<DockEntry>| {
            match (this.upgrade(), weak_shell.upgrade()) {
                (Some(dock), Some(shell)) => dock.delegate(&shell, delegate),
                _ => Item::new(),
            }
        }));
        // The model is set once the dock exists (`connect`): the delegates need it.
        list.add_content(&repeater.item);
        item.scope().add(
            cloned!(this => repeater.item_removed.connect(move |(_, removed)| {
                if let Some(dock) = this.upgrade() {
                    dock.delegates.borrow_mut().remove(&removed.id());
                }
            })),
        );

        // CellLayout's drag outline at the room (Widgets/DropOutline.qml): the held icon's silhouette where it will
        // land, fading in and out; it stays where it was while it fades out. Over the list, not in it, which clips.
        let outline = DropOutline::new(shell, profile.clone());
        let outline_slot = Prop::new(0);
        outline.item.x.bind(cloned!(list_item, vertical, padding, slot, buttons, outline_slot, content_x => move || {
            let list_x = list_item.upgrade().map_or(0.0, |list| f64::from(list.x.get()));
            let along = f64::from(outline_slot.get() + buttons.get()) * slot.get() - f64::from(content_x.get());
            (list_x + if vertical.get() { padding.get() } else { along }) as f32
        }));
        outline.item.y.bind(cloned!(list_item, vertical, padding, slot, buttons, outline_slot, content_y => move || {
            let list_y = list_item.upgrade().map_or(0.0, |list| f64::from(list.y.get()));
            let along = f64::from(outline_slot.get() + buttons.get()) * slot.get() - f64::from(content_y.get());
            (list_y + if vertical.get() { along } else { padding.get() }) as f32
        }));
        outline
            .size
            .bind(cloned!(icon_size => move || icon_size.get()));
        outline
            .shown
            .bind(cloned!(room_index => move || room_index.get() >= 0));
        let dragged = cloned!(drag_controller => Memo::new(move || drag_controller.item.get()));
        outline
            .icon_name
            .bind(cloned!(home_items, dragged => move || match dragged.get() {
                Some(dragged) if dragged.kind == Kind::App => home_items
                    .entry_of(&dragged.app)
                    .map(|entry| entry.icon().to_owned())
                    .unwrap_or_default(),
                _ => String::new(),
            }));
        outline.label.bind(cloned!(dragged => move || {
            dragged.get().map(|dragged| dragged.name).unwrap_or_default()
        }));
        outline
            .folder_items
            .bind(cloned!(home_items, dragged => move || {
                let dragged = dragged.get()?;
                if dragged.kind != Kind::Folder {
                    return None;
                }
                let folder = if dragged.id.is_empty() {
                    None
                } else {
                    home_items.resolve(&dragged.id)
                };
                let entries = folder.map(|folder| folder.entries).unwrap_or_default();
                Some(
                    entries
                        .iter()
                        .map(|entry| {
                            let found = home_items.entry_of(&entry.app);
                            PreviewItem {
                                id: entry.id.clone(),
                                kind: "app".to_owned(),
                                app: entry.app.clone(),
                                icon_name: found
                                    .as_ref()
                                    .map(|found| found.icon().to_owned())
                                    .unwrap_or_default(),
                                name: found
                                    .as_ref()
                                    .map(|found| found.name().to_owned())
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or_else(|| entry.app.clone()),
                            }
                        })
                        .collect(),
                )
            }));
        item.scope()
            .add(cloned!(outline_slot => room_index.on_change(move |&room| {
                if room >= 0 {
                    outline_slot.set(room);
                }
            })));
        item.add_child(&outline.item);

        // The zone "dock" for drags: always published, it moves with the dock (dockModel.js zone).
        let dock_zone = cloned!(vertical, root, profile, padding, rest_placement, drop_placement, scroll, apps,
            pinned_count => Memo::new(move || {
            let dock = root.upgrade().map_or_else(Rect::default, |root| {
                Rect::new(
                    f64::from(root.x.get()),
                    f64::from(root.y.get()),
                    f64::from(root.width.get()),
                    f64::from(root.height.get()),
                )
            });
            let pinned = pinned_count.get();
            apps.with(|apps| {
                dock_model::zone(&ZoneInput {
                    vertical: vertical.get(),
                    dock,
                    span: profile.work_area.get(),
                    padding: padding.get(),
                    placement: rest_placement.get(),
                    drop_placement: Some(drop_placement.get()),
                    scroll: scroll.get(),
                    entries: &apps[..pinned.min(apps.len())],
                })
            })
        }));

        // Every press on the dock, by a finger, a stylus or a pointer's left button, from the press to the lift
        // wherever it goes: the items' press feedback, long press and drag. Passive: it takes the point from nothing.
        let pointer = PointHandler::new(&item);
        pointer.accepted_devices.set(DeviceSet::ALL);
        // Once it has the drag it keeps it: nothing, the dock's list neither, takes the finger back. Not while an icon
        // is lifted, nor for a pointer pressed on an item (it drags the item). A finger's or a pen's only: a mouse
        // drags items and clicks the buttons, it does not swipe.
        let pointer_on_item = Prop::new(false);
        let touch_drag = TouchDragHandler::new(&item, &shell.services.hyperwm);
        let drag = &touch_drag.drag;
        let (active, lifting) = (drag.active.clone(), touch_drag.lifting.clone());
        drag.enabled
            .bind(cloned!(drag_here, pointer_on_item => move || {
                (!drag_here.get() && !pointer_on_item.get()) || active.get() || lifting.get()
            }));
        drag.x_axis
            .bind(cloned!(vertical => move || DragAxisConfig {
                enabled: vertical.get(),
                ..DragAxisConfig::default()
            }));
        drag.y_axis
            .bind(cloned!(vertical => move || DragAxisConfig {
                enabled: !vertical.get(),
                ..DragAxisConfig::default()
            }));
        drag.drag_threshold
            .bind(cloned!(swipe_params => move || Some(swipe_params.get().1.ceil() as f32)));

        Dock {
            item,
            profile,
            vertical,
            screen_name,
            icon_size,
            spacing,
            slot,
            padding,
            margin,
            tablet,
            buttons,
            apps,
            pinned_count,
            layout,
            placement,
            apps_requested: Signal::new(),
            overview_requested: Signal::new(),
            home_requested: Signal::new(),
            this,
            shell: Rc::downgrade(shell),
            drag_controller,
            drag_here,
            item_drag,
            room_index,
            dock_zone,
            swipe,
            swipe_params,
            dragging,
            pressed_key,
            pointer_on_item,
            press_touch: Cell::new(false),
            last_point: Cell::new((0.0, 0.0)),
            tracker,
            list,
            all_apps,
            overview,
            home,
            rows,
            repeater,
            delegates: RefCell::new(HashMap::new()),
            outline,
            pointer,
            drag: touch_drag,
        }
    }

    /// Connects what needs the finished dock (handlers held in the item's scope).
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let this = self.this.clone();

        self.repeater
            .model
            .set(Some(model_from_prop(&self.rows, |entry: &DockEntry| {
                entry.key.clone()
            })));

        // onDockZoneChanged, Component.onCompleted, Component.onDestruction.
        let (drag, screen) = (self.drag_controller.clone(), self.screen_name.clone());
        scope.add(
            cloned!(drag, screen => self.dock_zone.on_change(move |zone| {
                drag.publish_zone(&screen, Zone::Dock(Some(zone.clone())));
            })),
        );
        drag.publish_zone(&screen, Zone::Dock(Some(self.dock_zone.get_untracked())));
        scope.on_drop(move || drag.publish_zone(&screen, Zone::Dock(None)));

        // The swipe is a binding in the QML: a new object whenever its axis or slop changes.
        scope.add(
            cloned!(this => self.swipe_params.on_change(move |&(axis, slop)| {
                if let Some(dock) = this.upgrade() {
                    *dock.swipe.borrow_mut() = drawer::create_swipe(axis, slop);
                }
            })),
        );
        scope.add(
            cloned!(this => self.tracker.long_press.connect(move |&(x, y)| {
                if let Some(dock) = this.upgrade() {
                    dock.item_long_press(x, y);
                }
            })),
        );
        scope.add(
            cloned!(this => self.all_apps.apps_requested.connect(move |()| {
                if let Some(dock) = this.upgrade() {
                    dock.apps_requested.emit(());
                }
            })),
        );
        scope.add(
            cloned!(this => self.overview.overview_requested.connect(move |()| {
                if let Some(dock) = this.upgrade() {
                    dock.overview_requested.emit(());
                }
            })),
        );
        scope.add(cloned!(this => self.home.home_requested.connect(move |()| {
            if let Some(dock) = this.upgrade() {
                dock.home_requested.emit(());
            }
        })));

        // The window-level pointer.
        scope.add(
            cloned!(this => self.pointer.pressed.connect(move |point: &PointEvent| {
                let Some(dock) = this.upgrade() else {
                    return;
                };
                let touch = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus);
                // HyperWM turns a finger resting half a second into a right click, cancelling the touch first: a
                // slow drag or a lifted icon would end there. Its `cancellongpress` dispatcher keeps this touch (the
                // items' long press is the dock's own).
                if touch && let Some(shell) = dock.shell.upgrade() {
                    shell.services.hyperwm.dispatch(CANCEL_LONG_PRESS_DISPATCH);
                }
                let at = point.window_position;
                dock.item_press(f64::from(at.x), f64::from(at.y), now_ms(), touch);
            })),
        );
        scope.add(
            cloned!(this => self.pointer.moved.connect(move |point: &PointEvent| {
                if let Some(dock) = this.upgrade() {
                    let at = point.window_position;
                    dock.item_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            })),
        );
        // A cancelled touch ends a lifted icon's drag as a cancel (it flies back), a release drops it.
        scope.add(
            cloned!(this => self.pointer.released.connect(move |point: &PointEvent| {
                if let Some(dock) = this.upgrade() {
                    let at = point.window_position;
                    dock.item_release(f64::from(at.x), f64::from(at.y), now_ms());
                }
            })),
        );
        scope.add(cloned!(this => self.pointer.canceled.connect(move |()| {
            if let Some(dock) = this.upgrade() {
                dock.item_cancel();
            }
        })));

        // The drag of the dock across its edge (the TouchDragHandler): the press and the moves while active, the
        // release at the last point once the finger lifted, a cancel when the touch was cancelled.
        scope.add(
            cloned!(this => self.drag.drag.active.on_change(move |&active| {
                let Some(dock) = this.upgrade() else {
                    return;
                };
                if active {
                    let press = dock.drag.scene_press_position();
                    let at = dock.drag.scene_position();
                    let t = now_ms();
                    dock.pointer_press(f64::from(press.x), f64::from(press.y), t);
                    dock.pointer_move(f64::from(at.x), f64::from(at.y), t);
                }
            })),
        );
        scope.add(cloned!(this => self.drag.drag.centroid.on_change(move |_| {
            let Some(dock) = this.upgrade() else {
                return;
            };
            if dock.drag.drag.active.get_untracked() {
                let at = dock.drag.scene_position();
                dock.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
            }
        })));
        scope.add(cloned!(this => self.drag.lifted.connect(move |_| {
            if let Some(dock) = this.upgrade() {
                let at = dock.drag.last_scene.get_untracked();
                dock.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
            }
        })));
        scope.add(cloned!(this => self.drag.cancelled.connect(move |()| {
            if let Some(dock) = this.upgrade() {
                dock.pointer_cancel();
            }
        })));

        // A finger played by IPC on the dock (HYPER_SHELL_DEV=1, ShellState.drawerPointerPlayed): the same path as a
        // real one, to the drag of all apps and to the items' long press and drag; one that neither moved past the
        // slop nor was held is a tap on the button under it.
        if let Some(shell) = self.shell.upgrade() {
            scope.add(
                cloned!(this => shell.shell_state.drawer_pointer_played.connect(move |played| {
                    if let Some(dock) = this.upgrade() {
                        dock.played(played);
                    }
                })),
            );
        }
    }

    /// `onDrawerPointerPlayed(screen, surface, phase, x, y)`.
    fn played(&self, played: &PlayedPointer) {
        if played.screen != self.screen_name || played.surface != "dock" {
            return;
        }
        let (x, y, t) = (played.x, played.y, now_ms());
        match played.phase {
            PointerPhase::Press => {
                self.pointer_press(x, y, t);
                self.item_press(x, y, t, true);
            }
            PointerPhase::Move => {
                self.pointer_move(x, y, t);
                self.item_move(x, y, t);
            }
            PointerPhase::Cancel => {
                drawer::swipe_cancel(&mut self.swipe.borrow_mut());
                self.dragging.set(false);
                self.item_cancel();
            }
            PointerPhase::Release => {
                let lifted = self.item_drag.get_untracked();
                let pressed = self.tracker.pressed.get_untracked();
                self.pointer_release(x, y, t);
                self.item_release(x, y, t);
                if !lifted
                    && pressed
                    && !self.tracker.long_pressed.get_untracked()
                    && !self.tracker.beyond_slop.get_untracked()
                {
                    self.play_tap(x, y);
                }
            }
        }
    }

    /// One delegate of the repeater: a `DockButton` in its slot.
    fn delegate(&self, shell: &Shell, delegate: &Delegate<DockEntry>) -> Item {
        let button = DockButton::new(shell, self.profile.clone());
        let (layout, buttons, slot, vertical, padding, margin, icon_size) = (
            &self.layout,
            &self.buttons,
            &self.slot,
            &self.vertical,
            &self.padding,
            &self.margin,
            &self.icon_size,
        );
        let index = delegate.index.clone();
        let data = delegate.data.clone();
        let slot_index = cloned!(layout, index => Memo::new(move || {
            let index = index.get();
            layout.with(|layout| layout.slots.get(index).copied().unwrap_or(index as i32))
        }));
        let along = cloned!(buttons, slot => Memo::new(move || {
            f64::from(slot_index.get() + buttons.get()) * slot.get()
        }));
        button
            .item
            .x
            .bind(cloned!(vertical, padding, along => move || {
                (if vertical.get() { padding.get() } else { along.get() }) as f32
            }));
        button
            .item
            .y
            .bind(cloned!(vertical, padding, along => move || {
                (if vertical.get() { along.get() } else { padding.get() }) as f32
            }));
        button
            .item
            .width
            .bind(cloned!(icon_size => move || icon_size.get() as f32));
        button
            .item
            .height
            .bind(cloned!(icon_size => move || icon_size.get() as f32));
        button
            .vertical
            .bind(cloned!(vertical => move || vertical.get()));
        button.padding.bind(cloned!(margin => move || margin.get()));
        button.app.bind(cloned!(data => move || Some(data.get())));
        let (press_shown, pressed_key) = (&self.tracker.press_shown, &self.pressed_key);
        button.pressed.bind(cloned!(press_shown, pressed_key, data => move || {
            press_shown.get() && data.with(|entry| pressed_key.with(|pressed| *pressed == entry.key))
        }));
        let (drag, screen) = (&self.drag_controller, &self.screen_name);
        button.hidden.bind(cloned!(drag, screen, data => move || {
            let (pinned, id) = data.with(|entry| (entry.pinned, entry.id.clone()));
            pinned && drag.hides_item(&screen, &id)
        }));
        let drag_here = &self.drag_here;
        button
            .accepting
            .bind(cloned!(drag, drag_here, data => move || {
                let (pinned, id) = data.with(|entry| (entry.pinned, entry.id.clone()));
                pinned
                    && drag_here.get()
                    && drag.target.with(|target| target.kind() == "dock")
                    && drag.accepting_item.with(|accepting| *accepting == id)
            }));
        let long_pressed = &self.tracker.long_pressed;
        button
            .tap_blocked
            .bind(cloned!(long_pressed => move || long_pressed.get()));
        let _ = button.item.x.behavior(reorder_anim());
        let _ = button.item.y.behavior(reorder_anim());
        let item = button.item.clone();
        self.delegates.borrow_mut().insert(item.id(), button);
        item
    }

    /// The delegates in row order (`repeater.itemAt(k)`).
    fn row_buttons(&self) -> Vec<Rc<DockButton>> {
        let delegates = self.delegates.borrow();
        (0..self.repeater.count())
            .filter_map(|k| {
                let item = self.repeater.item_at(k)?;
                delegates.get(&item.id()).cloned()
            })
            .collect()
    }

    /// `swipe.slop`: the touch slop of the dock's drag, logical px (tracked; the frame's side band drags with it).
    pub fn swipe_slop(&self) -> f64 {
        self.swipe_params.get().1
    }

    /// `pointerPress(x, y, t)`: the drag of the dock (all apps), the screen's logical px, t in ms.
    pub fn pointer_press(&self, x: f64, y: f64, t: f64) {
        drawer::swipe_press(&mut self.swipe.borrow_mut(), x, y, t);
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        // An item lifted from the dock has the finger.
        if self.item_drag.get_untracked() {
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let state = &shell.shell_state;
        let directions = drawer::directions(state.drawer_state(&self.screen_name).name());
        let step = drawer::swipe_move(&mut self.swipe.borrow_mut(), x, y, t, directions, false);
        let Some(step) = step else {
            return;
        };
        if step.begin && !state.begin_drawer_drag(&self.screen_name) {
            drawer::swipe_cancel(&mut self.swipe.borrow_mut());
            return;
        }
        self.dragging.set(true);
        state.drag_drawer(&self.screen_name, step.pixels);
    }

    /// `pointerRelease(x, y, t)`.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        self.dragging.set(false);
        let end = drawer::swipe_release(&mut self.swipe.borrow_mut(), x, y, t);
        if end.dragged
            && let Some(shell) = self.shell.upgrade()
        {
            shell
                .shell_state
                .end_drawer_drag(&self.screen_name, end.velocity);
        }
    }

    /// `pointerCancel()`: the touch was cancelled (Qt or the compositor took it, the pull to the navigation above the
    /// dock's lowest part): all apps settles where it is nearest, with no speed (Launcher3 ends a cancelled drag with
    /// none).
    pub fn pointer_cancel(&self) {
        self.dragging.set(false);
        let end = drawer::swipe_cancel(&mut self.swipe.borrow_mut());
        if end.dragged
            && let Some(shell) = self.shell.upgrade()
        {
            shell.shell_state.end_drawer_drag(&self.screen_name, 0.0);
        }
    }

    /// `entryAt(x, y)`: the entry under a point of the screen. Each takes its slot along the edge, half the spacing
    /// on either side.
    fn entry_at(&self, x: f64, y: f64) -> Option<Hit> {
        let at = Point::new(x as f32, y as f32);
        let local = self.item.map_from_item(at, None);
        if local.x < 0.0
            || local.y < 0.0
            || local.x >= self.item.width.get_untracked()
            || local.y >= self.item.height.get_untracked()
        {
            return None;
        }
        let point = self.list.content_item.map_from_item(at, None);
        let vertical = self.vertical.get_untracked();
        let along = f64::from(if vertical { point.y } else { point.x });
        let half = self.spacing.get_untracked() / 2.0;
        let icon_size = self.icon_size.get_untracked();
        let slot = self.slot.get_untracked();
        let buttons = self.buttons.get_untracked();
        if buttons > 0 && along >= -half && along < icon_size + half {
            return Some(Hit::Header {
                key: ALL_APPS_KEY,
                button: self.all_apps.clone(),
            });
        }
        if buttons > 1 && along >= slot - half && along < slot + icon_size + half {
            return Some(Hit::Header {
                key: OVERVIEW_KEY,
                button: self.overview.clone(),
            });
        }
        if buttons > 2 && along >= 2.0 * slot - half && along < 2.0 * slot + icon_size + half {
            return Some(Hit::Header {
                key: HOME_KEY,
                button: self.home.clone(),
            });
        }
        for (index, button) in self.row_buttons().into_iter().enumerate() {
            let start = f64::from(if vertical {
                button.item.y.get_untracked()
            } else {
                button.item.x.get_untracked()
            });
            if along >= start - half && along < start + icon_size + half {
                let entry = button.app.get_untracked()?;
                return Some(Hit::Entry {
                    entry,
                    index,
                    button,
                });
            }
        }
        None
    }

    /// `hitByKey(key)`.
    fn hit_by_key(&self, key: &str) -> Option<Hit> {
        let headers = [
            (ALL_APPS_KEY, 0, &self.all_apps),
            (OVERVIEW_KEY, 1, &self.overview),
            (HOME_KEY, 2, &self.home),
        ];
        if let Some(&(key, place, button)) = headers.iter().find(|(header, ..)| *header == key) {
            return (self.buttons.get_untracked() > place).then(|| Hit::Header {
                key,
                button: button.clone(),
            });
        }
        self.row_buttons()
            .into_iter()
            .enumerate()
            .find_map(|(index, button)| {
                let entry = button.app.get_untracked()?;
                (entry.key == key).then_some(Hit::Entry {
                    entry,
                    index,
                    button,
                })
            })
    }

    /// `itemPress(x, y, t, touch)`: the press feedback, the long press and a pointer's drag of an item.
    pub fn item_press(&self, x: f64, y: f64, t: f64, touch: bool) {
        self.last_point.set((x, y));
        self.press_touch.set(touch);
        let hit = if self.drag_controller.active.get_untracked() {
            None
        } else {
            self.entry_at(x, y)
        };
        self.pressed_key
            .set(hit.as_ref().map(Hit::key).unwrap_or_default());
        let Some(hit) = hit else {
            return;
        };
        self.pointer_on_item
            .set(!touch && matches!(&hit, Hit::Entry { entry, .. } if entry.pinned));
        self.tracker.press(x, y, t, touch);
    }

    /// `itemMove(x, y, t)`.
    pub fn item_move(&self, x: f64, y: f64, t: f64) {
        self.last_point.set((x, y));
        if self.item_drag.get_untracked() {
            self.drag_controller.move_to(x, y, t);
            return;
        }
        if !self.tracker.pressed.get_untracked() {
            return;
        }
        self.tracker.move_to(x, y, t);
        // DragOptions.isMouseDrag: a pointer drags a pinned item at once, without its menu.
        if self.pointer_on_item.get_untracked()
            && self.tracker.beyond_slop.get_untracked()
            && !self.drag_controller.active.get_untracked()
            && let Some(hit) = self.hit_by_key(&self.pressed_key.get_untracked())
            && matches!(&hit, Hit::Entry { entry, .. } if entry.pinned)
        {
            self.begin_item_drag(&hit, x, y, false, false);
        }
    }

    /// Whether the lifted icon's drag is going on (`preDrag` or `dragging`).
    fn lifted_drag_going(&self) -> bool {
        self.item_drag.get_untracked()
            && matches!(
                self.drag_controller.phase.get_untracked(),
                DragPhase::PreDrag | DragPhase::Dragging
            )
    }

    /// `itemRelease(x, y, t)`.
    pub fn item_release(&self, x: f64, y: f64, t: f64) {
        self.last_point.set((x, y));
        if self.lifted_drag_going() {
            self.drag_controller.release(x, y, t);
        }
        self.tracker.release(x, y, t);
        self.pointer_on_item.set(false);
    }

    /// `itemCancel()`.
    pub fn item_cancel(&self) {
        if self.lifted_drag_going() {
            self.drag_controller.cancel();
        }
        self.tracker.cancel();
        self.pointer_on_item.set(false);
    }

    /// `itemLongPress(x, y)`: a finger's long press. A pinned item lifts (the pre-drag) and opens its menu; a running
    /// app that is in no item opens its menu only (Launcher3 drags only hotseat items); the buttons do nothing. The
    /// menu is the home overlay's (DockButton.openMenu), asked for once the item is lifted, as the overlay closes
    /// other popups when a pre-drag starts.
    fn item_long_press(&self, _x: f64, _y: f64) {
        let Some(hit) = self.hit_by_key(&self.pressed_key.get_untracked()) else {
            return;
        };
        let Hit::Entry {
            entry,
            index,
            button,
        } = &hit
        else {
            return;
        };
        if self.drag_controller.active.get_untracked() {
            return;
        }
        let (x, y) = self.last_point.get();
        let lifted = entry.pinned && self.begin_item_drag(&hit, x, y, true, true);
        button.open_menu(!self.press_touch.get(), lifted, *index as i32);
    }

    /// `beginItemDrag(hit, x, y, touch, withPopup)`: the item lifts; the drag of all apps stops and the drag takes the
    /// finger.
    fn begin_item_drag(&self, hit: &Hit, x: f64, y: f64, touch: bool, with_popup: bool) -> bool {
        let Hit::Entry { entry, index, .. } = hit else {
            return false;
        };
        let button = hit.button();
        let icon_size = self.icon_size.get_untracked();
        let corner = button.item.map_to_item(Point::new(0.0, 0.0), None);
        let rect = Rect::new(
            f64::from(corner.x),
            f64::from(corner.y),
            icon_size,
            icon_size,
        );
        let item = if entry.kind == Kind::Folder {
            DragItem {
                id: entry.id.clone(),
                kind: Kind::Folder,
                app: String::new(),
                name: entry.name.clone(),
                items: button.folder_items.get_untracked().unwrap_or_default(),
            }
        } else {
            DragItem {
                id: entry.id.clone(),
                kind: Kind::App,
                app: entry.app_id.clone(),
                name: button.name.get_untracked(),
                items: Vec::new(),
            }
        };
        let source = Source {
            output: self.screen_name.clone(),
            index: Some(*index as i64),
            rect: Some(rect),
            ..Source::new(Container::Dock, Container::Dock)
        };
        let press = self.tracker.press_position.get_untracked();
        if !self.drag_controller.begin(
            &self.screen_name,
            item,
            source,
            x,
            y,
            rect.x - press.x,
            rect.y - press.y,
            icon_size,
            touch,
            with_popup,
        ) {
            return false;
        }
        drawer::swipe_cancel(&mut self.swipe.borrow_mut());
        self.dragging.set(false);
        true
    }

    /// `playTap(x, y)`: a tap played at a screen point: the button there, as a click on it.
    pub fn play_tap(&self, x: f64, y: f64) {
        if let Some(hit) = self.entry_at(x, y) {
            hit.button().open();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use hyper_shell_logic::core::home_items::Where;
    use hypertk::core::EventLoop;
    use hypertk::core::geom::Size;
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;
    use hypertk_svc_desktop::DesktopEntry;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::core::shell_state::{DrawerState, ItemMenuRequest};
    use crate::services::desktop_entries::AppEntry;
    use crate::services::toplevels::Toplevel;

    const SCREEN: &str = "HEADLESS-1";

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A desktop entry without `Exec` (launching it fails: a test never starts a program).
    fn entry(id: &str, name: &str) -> AppEntry {
        let text = format!("[Desktop Entry]\nType=Application\nName={name}\n");
        let parsed =
            DesktopEntry::parse(&text, &format!("{id}.desktop"), Path::new("/fixture"), None)
                .expect("a fixture entry");
        AppEntry::new(Arc::new(parsed))
    }

    fn in_dock(index: i64) -> Where {
        Where {
            container: Container::Dock,
            index: Some(index),
            output: String::new(),
            col: None,
            row: None,
            folder_id: String::new(),
        }
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        window: HeadlessWindow,
        dock: Rc<Dock>,
        /// The dock items' ids: files, browser.
        ids: Vec<String>,
        /// How often the running terminal was activated.
        activations: Rc<Cell<u32>>,
    }

    /// A 1280 × 720 screen at 1 px/dp with a pointer and no touchscreen (`HYPER_SHELL_INPUT`), the dock items
    /// "org.example.Files" and "browser-b", a window of "term-a" (in no item) and one of "org.example.files" (the
    /// Files item's app in other case), the dock on its strip as the frame places it at rest.
    fn fixture(input: &str) -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            ..HeadlessOptions::default()
        });
        shell.services.desktop_entries.set_entries(vec![
            entry("org.example.Files", "Files"),
            entry("browser-b", "Browser"),
            entry("term-a", "Terminal"),
        ]);
        let files = shell.home_items.place_app("org.example.Files", &in_dock(0));
        let browser = shell.home_items.place_app("browser-b", &in_dock(1));
        assert!(!files.is_empty() && !browser.is_empty(), "the dock's items");
        let activations = Rc::new(Cell::new(0));
        let counter = activations.clone();
        shell.services.toplevels.toplevels.set(vec![
            Toplevel::new(
                1,
                "term-a",
                "Terminal",
                false,
                vec![SCREEN.into()],
                move || {
                    counter.set(counter.get() + 1);
                },
            ),
            Toplevel::new(
                2,
                "org.example.files",
                "Files",
                true,
                vec![SCREEN.into()],
                || {},
            ),
        ]);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let dock = Dock::new(&shell, profile.clone());
        let geometry = profile.drawer_geometry(0.0);
        dock.item.x.set(geometry.dock.x as f32);
        dock.item.y.set(geometry.dock.y as f32);
        dock.item.width.set(geometry.dock.width as f32);
        dock.item.height.set(geometry.dock.height as f32);
        dock.vertical.set(profile.dock_vertical.get());
        window.content_item().add_child(&dock.item);
        // Past the reorder animations.
        window.frames(ms(1000), ms(1400), ms(16));
        Fixture {
            shell,
            profile,
            window,
            dock,
            ids: vec![files, browser],
            activations,
        }
    }

    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
    const TABLET: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": true}"#;

    /// The screen point at the centre of slot `index` (after the buttons) of the dock at rest.
    fn slot_center(f: &Fixture, index: i32) -> (f64, f64) {
        let placement = f.dock.placement.get();
        let along = dock_model::slot_start(&placement, index, 0.0) + placement.icon_size / 2.0;
        let across = placement.content.x + placement.icon_size / 2.0;
        if placement.vertical {
            (placement.content.x + placement.icon_size / 2.0, along)
        } else {
            (
                along,
                placement.content.y + placement.icon_size / 2.0 + 0.0 * across,
            )
        }
    }

    fn play(f: &Fixture, phase: PointerPhase, (x, y): (f64, f64)) {
        f.shell
            .shell_state
            .drawer_pointer_played
            .emit(PlayedPointer {
                screen: SCREEN.to_owned(),
                surface: "dock".to_owned(),
                phase,
                x,
                y,
            });
    }

    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    #[test]
    fn entries_are_the_items_then_the_running_apps() {
        let f = fixture(POINTER);
        let apps = f.dock.apps.get();
        let keys: Vec<&str> = apps.iter().map(|entry| entry.key.as_str()).collect();
        // dockModel.js build: the items in order ("item:<id>"), then the running app in no item ("run:<key>").
        assert_eq!(
            keys,
            [
                format!("item:{}", f.ids[0]).as_str(),
                format!("item:{}", f.ids[1]).as_str(),
                "run:term-a"
            ]
        );
        assert_eq!(
            apps.iter().map(|entry| entry.pinned).collect::<Vec<_>>(),
            [true, true, false]
        );
        // The window whose app id differs in case meets its item through HomeItems.keyOf.
        assert_eq!(apps[0].windows.len(), 1);
        assert!(apps[0].windows[0].activated);
        assert!(apps[1].windows.is_empty());
        assert_eq!(apps[2].app_id, "term-a");
        assert_eq!(f.dock.pinned_count.get(), 2);
        assert_eq!(f.dock.buttons.get(), 3);
        assert!(!f.dock.tablet.get());
        // Three delegates in slots 0, 1, 2 after the three buttons.
        let buttons = f.dock.row_buttons();
        assert_eq!(buttons.len(), 3);
        let slot = f.dock.slot.get();
        let padding = f.dock.padding.get();
        for (k, button) in buttons.iter().enumerate() {
            let along = (k as f64 + 3.0) * slot;
            let (x, y) = if f.dock.vertical.get() {
                (padding, along)
            } else {
                (along, padding)
            };
            assert_eq!(
                (button.item.x.get(), button.item.y.get()),
                (x as f32, y as f32),
                "entry {k}"
            );
        }
        assert!(f.dock.all_apps.item.visible.get());
        assert!(f.dock.overview.item.visible.get());
        // Home's button in the third slot (Dock.qml: x = vertical ? padding : 2 × slot, y = vertical ? 2 × slot :
        // padding), named "Home".
        assert!(f.dock.home.item.visible.get());
        assert_eq!(f.dock.home.action.get(), DockAction::Home);
        assert_eq!(f.dock.home.name.get(), "Home");
        let (x, y) = if f.dock.vertical.get() {
            (padding, 2.0 * slot)
        } else {
            (2.0 * slot, padding)
        };
        assert_eq!(
            (f.dock.home.item.x.get(), f.dock.home.item.y.get()),
            (x as f32, y as f32)
        );
    }

    /// Moves the dock to where the frame puts it for `progress` of all apps.
    fn place_dock(f: &Fixture, progress: f64) -> Rect {
        let geometry = f.profile.drawer_geometry(progress);
        f.dock.item.x.set(geometry.dock.x as f32);
        f.dock.item.y.set(geometry.dock.y as f32);
        f.dock.item.width.set(geometry.dock.width as f32);
        f.dock.item.height.set(geometry.dock.height as f32);
        f.shell
            .shell_state
            .drawer_progress
            .set(std::collections::BTreeMap::from([(
                SCREEN.to_owned(),
                progress,
            )]));
        geometry.dock
    }

    #[test]
    fn the_icons_have_the_same_space_on_both_sides() {
        use hypertk::gvariant::Variant;
        let f = fixture(POINTER);
        // A 14-inch screen has a frame.
        f.shell
            .settings
            .displays
            .set(std::collections::BTreeMap::from([(
                SCREEN.to_owned(),
                std::collections::BTreeMap::from([("diagonal".to_owned(), Variant::Double(14.0))]),
            )]));
        let band = f.profile.dock_band.get();
        assert!(band > 0.0, "the frame's band");
        assert!(f.profile.dock_vertical.get());
        let icon = f.profile.dock_icon_size.get();
        let strip = place_dock(&f, 0.0);
        let work = f.profile.work_area.get();
        // The windows end where the strip starts: they never overlap the dock.
        assert_eq!(work.x + work.width, strip.x);
        // Landscape: the dock is on the right edge. Every button stands the same distance from the windows as from the
        // screen's edge: the dock's margin and the frame's band.
        let margin = (f.profile.layout.get().dock_thickness - icon) / 2.0;
        for button in [&f.dock.all_apps, &f.dock.overview, &f.dock.home] {
            let left = f64::from(f.dock.item.x.get() + button.item.x.get());
            let to_windows = left - (work.x + work.width);
            let to_edge = 1280.0 - (left + icon);
            assert!(
                (to_windows - to_edge).abs() < 1e-3,
                "{to_windows} {to_edge}"
            );
            assert!((to_windows - (margin + band)).abs() < 1e-3);
        }
        // The strip is thicker than the dock's own by the band.
        assert!((strip.width - (f.profile.layout.get().dock_thickness + band)).abs() < 1e-3);
        // The running line sits in the space the icon leaves on the screen's edge side.
        assert!((f.dock.margin.get() - margin).abs() < 1e-3);
        // With all apps open the dock lies against the frame's opposite band and its icons are centred in the strip.
        let open = place_dock(&f, 1.0);
        let left = f64::from(f.dock.item.x.get() + f.dock.all_apps.item.x.get());
        let space_before = left - open.x;
        let space_after = open.x + open.width - (left + icon);
        assert!(
            (space_before - space_after).abs() < 1e-3,
            "{space_before} {space_after}"
        );
    }

    #[test]
    fn tablet_mode_shows_the_items_only() {
        let f = fixture(TABLET);
        assert!(f.dock.tablet.get());
        assert_eq!(f.dock.buttons.get(), 0);
        let apps = f.dock.apps.get();
        assert_eq!(apps.len(), 2, "no running-only app");
        assert!(apps.iter().all(|entry| entry.pinned));
        assert!(!f.dock.all_apps.item.visible.get());
        assert!(!f.dock.overview.item.visible.get());
        assert!(!f.dock.home.item.visible.get());
        // No header is hit by its key either.
        assert!(f.dock.hit_by_key(HOME_KEY).is_none());
        assert!(f.dock.hit_by_key(ALL_APPS_KEY).is_none());
    }

    #[test]
    fn slots_and_placement_come_from_the_dock_model() {
        let f = fixture(POINTER);
        let profile = &f.profile;
        // dockModel.js: sizes from the profile, the padding centring the icons across the strip.
        assert_eq!(f.dock.icon_size.get(), profile.dock_icon_size.get());
        assert_eq!(f.dock.spacing.get(), profile.dock_spacing.get());
        assert_eq!(
            f.dock.slot.get(),
            profile.dock_icon_size.get() + profile.dock_spacing.get()
        );
        assert_eq!(
            f.dock.padding.get(),
            profile::dock_icon_offset(
                profile.dock_thickness.get(),
                profile.dock_icon_size.get(),
                profile.dock_band.get()
            )
        );
        assert_eq!(f.dock.layout.get(), dock_model::layout_slots(3, 2, -1, -1));
        let expected = dock_model::place(&PlaceInput {
            vertical: profile.dock_vertical.get(),
            lead: profile.dock_band.get(),
            strip: profile.dock_rect.get(),
            span: profile.work_area.get(),
            icon_size: profile.dock_icon_size.get(),
            spacing: profile.dock_spacing.get(),
            apps: 3,
            buttons: Some(3),
        });
        assert_eq!(f.dock.placement.get(), expected);
        // The list stands at the content along the edge, across the whole strip.
        let strip = profile.dock_rect.get();
        if expected.vertical {
            assert_eq!(f.dock.list.y.get(), (expected.content.y - strip.y) as f32);
            assert_eq!(f.dock.list.height.get(), expected.content.height as f32);
        } else {
            assert_eq!(f.dock.list.x.get(), (expected.content.x - strip.x) as f32);
            assert_eq!(f.dock.list.width.get(), expected.content.width as f32);
        }
        // The zone "dock" is published for the drags.
        let zones = f.shell.drag_controller.zones.get();
        let zone = zones
            .get(SCREEN)
            .and_then(|zones| zones.dock.clone())
            .expect("the dock's zone");
        assert_eq!(zone.pinned_count, 2);
        assert_eq!(
            zone.items
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<_>>(),
            f.ids
        );
        assert_eq!(zone.first_slot, dock_model::slot_start(&expected, 0, 0.0));
    }

    #[test]
    fn entry_at_finds_the_slot_with_half_the_spacing_around() {
        let f = fixture(POINTER);
        let key_at = |point: (f64, f64)| f.dock.entry_at(point.0, point.1).map(|hit| hit.key());
        assert_eq!(key_at(slot_center(&f, -3)).as_deref(), Some(ALL_APPS_KEY));
        assert_eq!(key_at(slot_center(&f, -2)).as_deref(), Some(OVERVIEW_KEY));
        assert_eq!(key_at(slot_center(&f, -1)).as_deref(), Some(HOME_KEY));
        assert_eq!(
            key_at(slot_center(&f, 0)),
            Some(format!("item:{}", f.ids[0]))
        );
        assert_eq!(
            key_at(slot_center(&f, 1)),
            Some(format!("item:{}", f.ids[1]))
        );
        assert_eq!(key_at(slot_center(&f, 2)).as_deref(), Some("run:term-a"));
        // Half the spacing past an icon's end still belongs to it; past that is nothing.
        let placement = f.dock.placement.get();
        let half = placement.spacing / 2.0;
        let (x, y) = slot_center(&f, 2);
        let end = placement.icon_size / 2.0 + half;
        let probe = |offset: f64| {
            if placement.vertical {
                (x, y + offset)
            } else {
                (x + offset, y)
            }
        };
        assert_eq!(key_at(probe(end - 0.5)).as_deref(), Some("run:term-a"));
        assert_eq!(key_at(probe(end + 0.5)), None);
        // Outside the dock: nothing.
        assert_eq!(key_at((1.0, 1.0)), None);
    }

    #[test]
    fn a_played_tap_opens_the_button_under_it() {
        let f = fixture(POINTER);
        let asked = Rc::new(Cell::new(0));
        let sink = asked.clone();
        f.dock
            .apps_requested
            .connect(move |()| sink.set(sink.get() + 1))
            .detach();
        let point = slot_center(&f, -3);
        play(&f, PointerPhase::Press, point);
        play(&f, PointerPhase::Release, point);
        assert_eq!(asked.get(), 1, "all apps");
        // The running terminal: its window comes (dockModel.js nextWindow).
        let point = slot_center(&f, 2);
        play(&f, PointerPhase::Press, point);
        play(&f, PointerPhase::Release, point);
        assert_eq!(f.activations.get(), 1);
        // A cancelled finger taps nothing.
        play(&f, PointerPhase::Press, point);
        play(&f, PointerPhase::Cancel, point);
        assert_eq!(f.activations.get(), 1);
    }

    #[test]
    fn a_played_finger_past_the_slop_drags_all_apps() {
        let f = fixture(POINTER);
        let (x, y) = slot_center(&f, 0);
        let slop = f.profile.dp(drawer::TOUCH_SLOP_DP);
        let away = |distance: f64| {
            if f.dock.vertical.get() {
                (x - distance, y)
            } else {
                (x, y - distance)
            }
        };
        play(&f, PointerPhase::Press, (x, y));
        play(&f, PointerPhase::Move, away(slop / 2.0));
        assert_eq!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Closed,
            "within the slop"
        );
        play(&f, PointerPhase::Move, away(slop + 40.0));
        assert_eq!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Dragging
        );
        assert!(f.dock.dragging.get());
        assert!(
            !f.dock.list.interactive.get(),
            "the list does not take the finger"
        );
        let progress = f
            .shell
            .shell_state
            .drawer_progress
            .get()
            .get(SCREEN)
            .copied()
            .unwrap_or(0.0);
        assert!(progress > 0.0, "all apps follows: {progress}");
        let activations = f.activations.get();
        play(&f, PointerPhase::Release, away(slop + 60.0));
        assert!(!f.dock.dragging.get());
        assert_ne!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Dragging
        );
        assert_eq!(f.activations.get(), activations, "a drag is no tap");
    }

    #[test]
    fn a_long_press_lifts_the_item_with_its_menu_and_a_release_in_place_keeps_the_menu() {
        let event_loop = event_loop();
        let f = fixture(POINTER);
        let requests = Rc::new(RefCell::new(Vec::<ItemMenuRequest>::new()));
        let sink = requests.clone();
        f.shell
            .shell_state
            .item_menu_requested
            .connect(move |request| sink.borrow_mut().push(request.clone()))
            .detach();
        let point = slot_center(&f, 1);
        play(&f, PointerPhase::Press, point);
        // CheckLongPressHelper: 0.75 × 500 ms.
        let deadline = Instant::now() + Duration::from_secs(3);
        while requests.borrow().is_empty() && Instant::now() < deadline {
            event_loop.dispatch(Some(ms(20))).expect("the loop");
        }
        {
            let requests = requests.borrow();
            assert_eq!(requests.len(), 1, "the long press asked for the menu");
            let request = &requests[0];
            assert_eq!(request.item.id, f.ids[1]);
            assert_eq!(request.item.app, "browser-b");
            assert_eq!(request.item.name, "Browser");
            assert_eq!(request.source.index, 1);
            assert!(!request.source.from_keyboard, "a finger's");
            // DockButton.qml: a pinned item's long press lifts it (PopupContainerWithArrow.createPreDragCondition):
            // the menu comes with the pre-drag.
            assert!(request.source.pre_drag, "the item was lifted");
            let entry = request.source.dock_entry.as_ref().expect("the dock entry");
            assert_eq!(entry.key, format!("item:{}", f.ids[1]));
        }
        let drag = &f.shell.drag_controller;
        assert!(drag.active.get());
        assert_eq!(drag.phase.get(), DragPhase::PreDrag);
        assert_eq!(drag.screen.get(), SCREEN);
        assert_eq!(
            drag.item.get().map(|item| item.id),
            Some(f.ids[1].clone()),
            "the dock item is dragged"
        );
        // Released in place (within 16 dp): the pre-drag ends, the menu stays, no tap.
        let ended = Rc::new(Cell::new(0));
        let sink = ended.clone();
        drag.pre_drag_ended
            .connect(move |_| sink.set(sink.get() + 1))
            .detach();
        play(&f, PointerPhase::Release, point);
        assert_eq!(ended.get(), 1, "preDragEnded");
        assert_eq!(drag.phase.get(), DragPhase::Idle);
        assert!(!drag.active.get());
        assert!(f.dock.tracker.long_pressed.get() || !f.dock.tracker.pressed.get());
        assert_eq!(requests.borrow().len(), 1, "the menu was asked for once");
    }

    #[test]
    fn a_mouse_click_on_a_button_reaches_it_through_the_window() {
        let f = fixture(POINTER);
        let asked = Rc::new(Cell::new(0));
        let sink = asked.clone();
        f.dock
            .overview_requested
            .connect(move |()| sink.set(sink.get() + 1))
            .detach();
        let (x, y) = slot_center(&f, -2);
        let at = Point::new(x as f32, y as f32);
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(2000));
        assert_eq!(
            f.dock.pressed_key.get(),
            OVERVIEW_KEY,
            "the passive pointer saw the press"
        );
        assert!(
            f.dock.overview.pressed.get(),
            "a pointer's press shows at once"
        );
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(2050));
        assert_eq!(asked.get(), 1);
        assert!(!f.dock.overview.pressed.get());
    }

    #[test]
    fn a_finger_dragging_the_dock_takes_over_from_the_buttons() {
        let f = fixture(POINTER);
        let (x, y) = slot_center(&f, 2);
        let slop = f.profile.dp(drawer::TOUCH_SLOP_DP);
        let away = |distance: f64| {
            let (x, y) = if f.dock.vertical.get() {
                (x - distance, y)
            } else {
                (x, y - distance)
            };
            Point::new(x as f32, y as f32)
        };
        let mut t = 3000;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            away(0.0),
            ms(t),
        );
        for step in 1..=8 {
            t += 16;
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                away(f64::from(step) * 10.0),
                ms(t),
            );
        }
        assert_eq!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Dragging
        );
        t += 16;
        f.window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            away(90.0 + slop),
            ms(t),
        );
        assert_eq!(f.activations.get(), 0, "the button's tap was taken over");
        assert_ne!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Dragging
        );
    }

    #[test]
    fn the_three_buttons_are_hit_by_key_with_their_names() {
        let f = fixture(POINTER);
        // Dock.qml hitByKey: { "allApps": [0, allApps], "overview": [1, overview], "home": [2, home] }.
        for (key, name) in [
            (ALL_APPS_KEY, "All apps"),
            (OVERVIEW_KEY, "Overview"),
            (HOME_KEY, "Home"),
        ] {
            let hit = f.dock.hit_by_key(key).expect(key);
            assert_eq!(hit.key(), key);
            assert!(matches!(hit, Hit::Header { .. }));
            assert_eq!(hit.button().name.get(), name);
        }
        assert_eq!(
            f.dock
                .hit_by_key(&format!("item:{}", f.ids[1]))
                .map(|hit| hit.key()),
            Some(format!("item:{}", f.ids[1]))
        );
        assert!(f.dock.hit_by_key("nothing").is_none());
    }

    #[test]
    fn a_played_tap_on_home_asks_for_home() {
        let f = fixture(POINTER);
        let asked = Rc::new(Cell::new((0, 0, 0)));
        for (signal, which) in [
            (&f.dock.apps_requested, 0),
            (&f.dock.overview_requested, 1),
            (&f.dock.home_requested, 2),
        ] {
            let sink = asked.clone();
            signal
                .connect(move |()| {
                    let (mut a, mut o, mut h) = sink.get();
                    match which {
                        0 => a += 1,
                        1 => o += 1,
                        _ => h += 1,
                    }
                    sink.set((a, o, h));
                })
                .detach();
        }
        let point = slot_center(&f, -1);
        play(&f, PointerPhase::Press, point);
        assert_eq!(f.dock.pressed_key.get(), HOME_KEY);
        play(&f, PointerPhase::Release, point);
        assert_eq!(asked.get(), (0, 0, 1));
        // A mouse click on it too.
        let at = Point::new(point.0 as f32, point.1 as f32);
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(2000));
        assert!(f.dock.home.pressed.get());
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(2050));
        assert_eq!(asked.get(), (0, 0, 2));
    }

    #[test]
    fn a_cancelled_drag_settles_all_apps_with_no_speed() {
        let f = fixture(POINTER);
        let (x, y) = slot_center(&f, 2);
        let away = |distance: f64| {
            let (x, y) = if f.dock.vertical.get() {
                (x - distance, y)
            } else {
                (x, y - distance)
            };
            Point::new(x as f32, y as f32)
        };
        // A quick finger: released, its speed would open all apps all the way.
        let mut t = 3000;
        f.window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            away(0.0),
            ms(t),
        );
        for step in 1..=6 {
            t += 16;
            f.window.motion(
                MotionAction::Move,
                DeviceClass::TouchScreen,
                away(f64::from(step) * 30.0),
                ms(t),
            );
        }
        assert_eq!(
            f.shell.shell_state.drawer_state(SCREEN),
            DrawerState::Dragging
        );
        assert!(f.dock.dragging.get());
        let progress = |f: &Fixture| {
            f.shell
                .shell_state
                .drawer_progress
                .get()
                .get(SCREEN)
                .copied()
                .unwrap_or(0.0)
        };
        let before = progress(&f);
        assert!(before > 0.0);
        // The compositor takes the touch: the drag ends with no speed (endDrawerDrag(screen, 0)), all apps settles
        // where drawer.js's release rule puts it from where it is.
        t += 16;
        f.window.motion(
            MotionAction::Cancel,
            DeviceClass::TouchScreen,
            away(180.0),
            ms(t),
        );
        assert!(!f.dock.dragging.get());
        let state = f.shell.shell_state.drawer_state(SCREEN);
        assert_ne!(state, DrawerState::Dragging);
        let metrics = f.shell.shell_state.drawer_metrics_of(SCREEN);
        let expected = drawer::release_target(
            before,
            0.0,
            0,
            drawer::fling_velocity(metrics.px_per_dp),
            drawer::success_progress(metrics.large_screen),
        );
        let target = match state {
            DrawerState::Opening | DrawerState::Open => 1,
            _ => 0,
        };
        assert_eq!(target, expected, "progress {before}, no speed");
        assert_eq!(f.activations.get(), 0);
    }
}
