// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/AppCell.qml
// See LICENSES/Apache-2.0.txt.
//
// The cell follows Launcher3's all apps cell (BubbleTextView, FolderIcon, FastBitmapDrawable) as the QML file describes
// it.
//
// One entry of the grid: an app's icon above its name (Launcher3's all apps cell, BubbleTextView), or a folder made in
// all apps (FolderIcon: up to four of its apps in a circle). A click or a tap starts the app or opens the folder; the
// right button asks for the app's menu. Its feedback is FastBitmapDrawable's, on the icon only and with no background
// (Widgets/AppIcon.qml): pressed, the icon grows to 1.1; pointed at, the same with a pointer. When it shows as pressed
// or hovered, and where a long press goes, is all apps' to say (DrawerContent.qml: Widgets/PressTracker.qml fed by
// its window-level pointer, so that only the cell the finger is directly on shows a press, and only after Android's
// tap timeout, as a view in a scrolling list does). The app the keyboard is on has ItemFocusIndicatorHelper's outline.
//
// A finger's tap reaches a TapHandler with Qt.NoButton; tapped comes before pressedChanged on release.
//
// PORT: `modelData` is the grid entry (`GridEntry`); its `entry.icon` the logic's desktop entry's icon; a folder's
// preview items are `widgets::folder_icon::PreviewItem`s (kind "app"). The `TapHandler`'s long press threshold of
// 3600 s keeps it out of reach as in the QML. A finger's tap is HyperTK's `Primary` (Qt's `NoButton`): neither is the
// right button.
//
// Owner: p3-drawer-navigation.

use std::rc::Rc;
use std::time::Duration;

use hyper_shell_logic::app_drawer::all_apps_layout::Layout;
use hyper_shell_logic::app_drawer::apps_model;
use hyper_shell_logic::core::all_apps_folders::{EntryType, GridEntry};
use hyper_shell_logic::geometry::Rect;
use hypertk::anim::Easing;
use hypertk::input::{Button, Buttons, CursorShape, DeviceSet};
use hypertk::{Anim, HoverHandler, Item, Memo, Prop, Rectangle, Signal, Subscription, TapHandler};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::widgets::app_icon::AppIcon;
use crate::widgets::folder_icon::PreviewItem;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// Workspace's folder creation feedback: `CONSUMPTION_ANIMATION_DURATION` (ms).
const ACCEPT_MS: u64 = 100;
/// `ACCEPT_SCALE_FACTOR`.
const ACCEPT_SCALE: f32 = 1.2;

/// One entry of all apps' grid (`AppCell.qml`): an app's icon above its name, or a folder made in all apps. A click
/// or a tap starts the app or opens the folder (`launched`); the right button asks for the app's menu
/// (`menu_requested`). When it shows as pressed or hovered is all apps' to say.
pub struct AppCell {
    pub item: Item,
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub profile: Rc<ScreenProfile>,
    /// `modelData`.
    pub entry: Prop<GridEntry>,
    /// `index`.
    pub index: Prop<i32>,
    /// `metrics` (all apps' layout).
    pub metrics: Prop<Layout>,
    /// `current`: the keyboard is on this entry.
    pub current: Prop<bool>,
    /// `blocked`: a popup is open over the grid.
    pub blocked: Prop<bool>,
    /// `pressable`.
    pub pressable: Prop<bool>,
    /// `taken`: the press went to a long press or a drag.
    pub taken: Prop<bool>,
    /// `spoiled`: the press was lost to a move of the list or of all apps.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub spoiled: Prop<bool>,
    /// `pressShown`.
    pub press_shown: Prop<bool>,
    /// `hoverShown`.
    pub hover_shown: Prop<bool>,
    /// `iconVisible`.
    pub icon_visible: Prop<bool>,
    /// `accepting`: an app held over it would make (or join) a folder.
    pub accepting: Prop<bool>,
    /// `isFolder`.
    pub is_folder: Memo<bool>,
    /// `key`.
    pub key: Memo<String>,
    /// `iconSize`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub icon_size: Memo<f64>,
    /// `iconRect`: the icon in this cell's coordinates.
    pub icon_rect: Memo<Rect>,
    /// `launched`.
    pub launched: Signal<()>,
    /// `menuRequested`.
    pub menu_requested: Signal<()>,
    /// `icon`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub icon: Rc<AppIcon>,
    /// The accept circle.
    _accept_circle: Rectangle,
    /// `tap`.
    _tap: TapHandler,
    _hover: HoverHandler,
    _subscriptions: Vec<Subscription>,
}

/// `Apps.folderPreview(modelData)` as the icon's preview items.
fn preview_items(entry: &GridEntry) -> Vec<PreviewItem> {
    apps_model::folder_preview(Some(entry))
        .into_iter()
        .map(|item| PreviewItem {
            id: item.id,
            kind: "app".to_owned(),
            app: item.app,
            icon_name: item.icon_name,
            name: item.name,
        })
        .collect()
}

impl AppCell {
    /// A delegate of the grid for an entry at an index, with all apps' layout.
    pub fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        entry: GridEntry,
        index: i32,
        metrics: Layout,
    ) -> Rc<AppCell> {
        let theme = shell.theme.clone();
        let item = Item::new();
        item.set_debug_name("AppCell");
        let entry = Prop::new(entry);
        let metrics = Prop::new(metrics);
        let current = Prop::new(false);
        let blocked = Prop::new(false);
        let pressable = Prop::new(true);
        let taken = Prop::new(false);
        let spoiled = Prop::new(false);
        let press_shown = Prop::new(false);
        let hover_shown = Prop::new(false);
        let icon_visible = Prop::new(true);
        let accepting = Prop::new(false);
        let is_folder =
            cloned!(entry => Memo::new(move || entry.with(|e| e.entry_type == EntryType::Folder)));
        let key = cloned!(entry => Memo::new(move || entry.with(|e| e.key.clone())));
        let icon_size = cloned!(metrics => Memo::new(move || metrics.with(|m| m.icon_size)));

        item.width
            .bind(cloned!(metrics => move || metrics.with(|m| m.slot_width) as f32));
        item.height
            .bind(cloned!(metrics => move || metrics.with(|m| m.slot_height) as f32));

        // Workspace's folder creation feedback on an app (Workspace.manageFolderFeedback with a PreviewBackground
        // animated to accept): a circle in the folder's fill under the icon, growing to ACCEPT_SCALE_FACTOR 1.2 over
        // CONSUMPTION_ANIMATION_DURATION 100 ms while an app held over it would make a folder with it.
        let accept_circle = Rectangle::new();
        item.add_child(&accept_circle);
        let icon = AppIcon::new(shell, profile.clone());
        item.add_child(&icon.item);
        icon.item.anchors().center_in(Some(&item));
        icon.item
            .width
            .bind(cloned!(metrics => move || metrics.with(|m| m.cell_width) as f32));
        icon.item
            .height
            .bind(cloned!(metrics => move || metrics.with(|m| m.cell_height) as f32));
        let icon_rect = {
            let (x, y, rect) = (
                icon.item.x.clone(),
                icon.item.y.clone(),
                icon.icon_rect.clone(),
            );
            Memo::new(move || {
                let r = rect.get();
                Rect::new(
                    f64::from(x.get()) + r.x,
                    f64::from(y.get()) + r.y,
                    r.width,
                    r.height,
                )
            })
        };
        accept_circle
            .x
            .bind(cloned!(icon_rect => move || icon_rect.get().x as f32));
        accept_circle
            .y
            .bind(cloned!(icon_rect => move || icon_rect.get().y as f32));
        accept_circle
            .width
            .bind(cloned!(icon_size => move || icon_size.get() as f32));
        {
            let width = accept_circle.width.clone();
            accept_circle.height.bind(move || width.get());
            let width = accept_circle.width.clone();
            accept_circle.radius.bind(move || width.get() / 2.0);
        }
        accept_circle
            .visible
            .bind(cloned!(is_folder => move || !is_folder.get()));
        accept_circle
            .color
            .bind(cloned!(theme => move || theme.surface_container_highest.get()));
        accept_circle
            .opacity
            .bind(cloned!(accepting, is_folder => move || {
                if accepting.get() && !is_folder.get() { 1.0 } else { 0.0 }
            }));
        accept_circle
            .scale
            .bind(cloned!(accepting, is_folder => move || {
                if accepting.get() && !is_folder.get() { ACCEPT_SCALE } else { 1.0 }
            }));
        let _ = accept_circle
            .opacity
            .behavior(Anim::duration_ms(ACCEPT_MS).easing(Easing::InOutQuad));
        let _ = accept_circle
            .scale
            .behavior(Anim::duration_ms(ACCEPT_MS).easing(Easing::InOutQuad));

        icon.icon_name.bind(cloned!(entry, is_folder => move || {
            if is_folder.get() {
                String::new()
            } else {
                entry.with(|e| e.item.entry.as_ref().map(|entry| entry.icon.clone()).unwrap_or_default())
            }
        }));
        icon.label
            .bind(cloned!(entry => move || entry.with(|e| e.name().to_owned())));
        icon.icon_size
            .bind(cloned!(icon_size => move || icon_size.get()));
        icon.label_lines
            .bind(cloned!(metrics => move || metrics.with(|m| m.label_lines) as u32));
        icon.label_size
            .bind(cloned!(metrics => move || metrics.with(|m| m.label_size)));
        icon.label_line_height
            .bind(cloned!(metrics => move || metrics.with(|m| m.label_line_height)));
        icon.folder_items.bind(cloned!(entry, is_folder => move || {
            if is_folder.get() {
                Some(entry.with(preview_items))
            } else {
                None
            }
        }));
        icon.running_apps.bind(cloned!(entry, is_folder => move || {
            if is_folder.get() {
                entry.with(|e| e.apps.iter().map(|app| app.id.clone()).collect())
            } else {
                vec![entry.with(|e| e.id().to_owned())]
            }
        }));
        icon.pressed
            .bind(cloned!(press_shown, pressable, spoiled, taken => move || {
                press_shown.get() && pressable.get() && !spoiled.get() && !taken.get()
            }));
        icon.hovered
            .bind(cloned!(hover_shown => move || hover_shown.get()));
        icon.focused.bind(cloned!(current => move || current.get()));
        icon.icon_visible
            .bind(cloned!(icon_visible => move || icon_visible.get()));
        icon.accepting
            .bind(cloned!(accepting, is_folder => move || accepting.get() && is_folder.get()));

        // The pointing hand only; hover feedback is all apps' (hoverShown).
        let hover = HoverHandler::new(&item);
        hover
            .enabled
            .bind(cloned!(blocked => move || !blocked.get()));
        hover.accepted_devices.set(DeviceSet::POINTER);
        hover.cursor_shape.set(Some(CursorShape::Pointer));

        // Taps and the right button. A finger's long press is all apps' (its PressTracker), so this handler has none:
        // its threshold is out of reach.
        let tap = TapHandler::new(&item);
        tap.enabled.bind(cloned!(blocked => move || !blocked.get()));
        tap.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Secondary),
        );
        tap.long_press_threshold
            .set(Some(Duration::from_secs(3600)));

        let launched: Signal<()> = Signal::new();
        let menu_requested: Signal<()> = Signal::new();
        let mut subscriptions = Vec::new();
        // onPressableChanged: a press shown when the cell stops being pressable is spoiled.
        subscriptions.push(
            pressable.on_change(cloned!(tap, spoiled => move |&pressable| {
                if !pressable && tap.pressed.get_untracked() {
                    spoiled.set(true);
                }
            })),
        );
        subscriptions.push(
            tap.pressed
                .on_change(cloned!(spoiled, pressable => move |&pressed| {
                    if pressed {
                        spoiled.set(!pressable.get_untracked());
                    }
                })),
        );
        subscriptions.push(tap.tapped.connect(
            cloned!(spoiled, taken, pressable, launched, menu_requested => move |event| {
                if spoiled.get_untracked() || taken.get_untracked() || !pressable.get_untracked() {
                    return;
                }
                if event.button == Button::Secondary {
                    menu_requested.emit(());
                } else {
                    launched.emit(());
                }
            }),
        ));

        Rc::new(AppCell {
            item,
            profile,
            entry,
            index: Prop::new(index),
            metrics,
            current,
            blocked,
            pressable,
            taken,
            spoiled,
            press_shown,
            hover_shown,
            icon_visible,
            accepting,
            is_folder,
            key,
            icon_size,
            icon_rect,
            launched,
            menu_requested,
            icon,
            _accept_circle: accept_circle,
            _tap: tap,
            _hover: hover,
            _subscriptions: subscriptions,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use hyper_shell_logic::app_drawer::all_apps_layout::{self, DockEdge, Mode};
    use hyper_shell_logic::app_drawer::apps_model::{AppItem, DesktopEntry};
    use hypertk::core::geom::{Point, Size};
    use hypertk::input::{DeviceClass, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn app_entry(id: &str, name: &str) -> GridEntry {
        GridEntry::app(&AppItem {
            id: id.to_owned(),
            name: name.to_owned(),
            entry: Some(DesktopEntry {
                id: id.to_owned(),
                name: name.to_owned(),
                icon: "folder".to_owned(),
                ..DesktopEntry::default()
            }),
            ..AppItem::default()
        })
    }

    fn layout() -> Layout {
        all_apps_layout::layout(&all_apps_layout::Input {
            mode: Mode::Desktop,
            area_width: 1200.0,
            area_height: 640.0,
            screen_width: 1280.0,
            screen_height: 720.0,
            px_per_dp: Some(1.0),
            dp: None,
            touch_first: false,
            dock_edge: DockEdge::Bottom,
        })
    }

    struct Fixture {
        window: HeadlessWindow,
        cell: Rc<AppCell>,
        launches: Rc<Cell<u32>>,
        menus: Rc<Cell<u32>>,
    }

    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions::default());
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let cell = AppCell::new(
            &shell,
            profile,
            app_entry("org.example.A", "A"),
            0,
            layout(),
        );
        window.content_item().add_child(&cell.item);
        let launches = Rc::new(Cell::new(0));
        let menus = Rc::new(Cell::new(0));
        {
            let launches = launches.clone();
            cell.launched
                .connect(move |()| launches.set(launches.get() + 1))
                .detach();
            let menus = menus.clone();
            cell.menu_requested
                .connect(move |()| menus.set(menus.get() + 1))
                .detach();
        }
        window.frame(ms(1000));
        Fixture {
            window,
            cell,
            launches,
            menus,
        }
    }

    #[test]
    fn the_cell_is_a_slot_with_the_icon_centred() {
        let f = fixture();
        let metrics = layout();
        assert!((f64::from(f.cell.item.width.get()) - metrics.slot_width).abs() < 1e-3);
        assert!((f64::from(f.cell.item.height.get()) - metrics.slot_height).abs() < 1e-3);
        assert_eq!(f.cell.icon_size.get(), metrics.icon_size);
        let rect = f.cell.icon_rect.get();
        assert_eq!(rect.width, metrics.icon_size);
        assert!(
            (rect.x
                - (f64::from(f.cell.icon.item.x.get())
                    + (metrics.cell_width - metrics.icon_size) / 2.0))
                .abs()
                < 1e-3
        );
        assert_eq!(f.cell.key.get(), "org.example.A");
        assert!(!f.cell.is_folder.get());
        assert_eq!(f.cell.icon.icon_name.get(), "folder");
        assert_eq!(f.cell.icon.running_apps.get(), ["org.example.A"]);
    }

    #[test]
    fn the_press_shows_only_while_pressable_and_not_taken_or_spoiled() {
        let f = fixture();
        f.cell.press_shown.set(true);
        assert!(f.cell.icon.pressed.get());
        f.cell.taken.set(true);
        assert!(!f.cell.icon.pressed.get());
        f.cell.taken.set(false);
        f.cell.pressable.set(false);
        assert!(!f.cell.icon.pressed.get());
        f.cell.pressable.set(true);
        f.cell.spoiled.set(true);
        assert!(!f.cell.icon.pressed.get());
    }

    #[test]
    fn a_click_launches_and_the_right_button_asks_for_the_menu() {
        let f = fixture();
        let at = Point::new(40.0, 40.0);
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(1100));
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(1150));
        assert_eq!(f.launches.get(), 1);
        f.window
            .mouse(MotionAction::Down, Button::Secondary, at, ms(1600));
        f.window
            .mouse(MotionAction::Up, Button::Secondary, at, ms(1650));
        assert_eq!((f.launches.get(), f.menus.get()), (1, 1));
        // A finger's tap launches.
        f.window
            .motion(MotionAction::Down, DeviceClass::TouchScreen, at, ms(2100));
        f.window
            .motion(MotionAction::Up, DeviceClass::TouchScreen, at, ms(2150));
        assert_eq!(f.launches.get(), 2);
        // A press that stopped being pressable is spoiled: its release starts nothing.
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(2600));
        f.cell.pressable.set(false);
        f.cell.pressable.set(true);
        assert!(f.cell.spoiled.get());
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(2650));
        assert_eq!(f.launches.get(), 2);
        // Blocked: no tap.
        f.cell.blocked.set(true);
        f.window
            .mouse(MotionAction::Down, Button::Primary, at, ms(3100));
        f.window
            .mouse(MotionAction::Up, Button::Primary, at, ms(3150));
        assert_eq!(f.launches.get(), 2);
    }

    #[test]
    fn the_accept_circle_grows_to_1_2_over_100_ms() {
        let f = fixture();
        assert_eq!(f.cell._accept_circle.opacity.get(), 0.0);
        f.cell.accepting.set(true);
        f.window.frame(ms(1001));
        f.window.frame(ms(1051));
        let scale = f.cell._accept_circle.scale.get();
        assert!(scale > 1.0 && scale < 1.2, "half way: {scale}");
        f.window.frame(ms(1110));
        assert_eq!(f.cell._accept_circle.scale.get(), 1.2);
        assert_eq!(f.cell._accept_circle.opacity.get(), 1.0);
        assert!(
            !f.cell.icon.accepting.get(),
            "an app's ring is the circle, not the icon's"
        );
        let _ = f.cell._tap.pressed.get();
    }
}
