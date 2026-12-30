// Ported from hyper-shell (Apache-2.0):
//   Modules/Home/HomeOverlayWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// The overlay is Launcher3's drag layer (DragLayer with DragView, DropTargetBar, Folder, PopupContainerWithArrow; AOSP
// android17-qpr2-release) as the QML file describes it.
//
// PORT: everything inside the `PanelWindow` is `HomeOverlay`, on the window's content item (as P1's
// `WallpaperContent`), so that it also lives in a headless window for the tests; the window binds its visibility,
// keyboard focus and input region (`mask`: `inputRect` minus the keyboard's rect, as rectangles) to the overlay's
// memos. The `MouseArea` is an exclusive `PointHandler` for the left and right buttons whose own point tells a finger
// (the passive `touchWatch` stays, for its dispatch of every touch). The `Keys.onPressed` of `content` is an
// `on_key` handler on the overlay's content item. `Qt.callLater(() => nameField.forceActiveFocus())` is the loop's
// idle callback. A dock entry's windows are its `WindowSnapshot`s' toplevels (`Toplevel::close`).
//
// Owner: p3-home.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::{DesktopGridZone, DesktopZone};
use hyper_shell_logic::core::folder_preview;
use hyper_shell_logic::core::home_items::{Container, Kind};
use hyper_shell_logic::core::uninstall::FailureMessage;
use hyper_shell_logic::geometry::{Point, Rect};
use hypertk::core::geom::{Color, Size};
use hypertk::handlers::PointEvent;
use hypertk::input::{Button, Buttons, DeviceClass, DeviceSet, InputEvent, KeyEvent};
use hypertk::wayland_client::Proxy;
use hypertk::{
    Anchors, Anim, ClippingRectangle, Component, Item, KeyboardInteractivity, Layer, LayerWindow,
    LayerWindowOptions, Loader, Memo, PointHandler, Prop, Screen, Subscription,
};

use crate::context::Shell;
use crate::core::drag_controller::{DragController, DragItem, Zone};
use crate::core::folder_state::FolderHost;
use crate::core::now_ms;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::shell_state::{
    DrawerState, ItemMenuRequest, MenuItem, MenuSource, PlayedPointer, PointerPhase,
};
use crate::home::desktop_grid::{DesktopGrid, GridMode};
use crate::home::drag_view::DragView;
use crate::home::drop_target_bar::DropTargetBar;
use crate::home::home::Home;
use crate::home::home_toast::HomeToast;
use crate::home::uninstall_dialog::UninstallDialog;
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::widgets::folder_panel::FolderPanel;
use crate::widgets::item_menu::{ItemMenu, MenuAction, MenuSide};
use crate::widgets::wallpaper_view::WallpaperView;

/// The namespace of the windows.
pub const NAMESPACE: &str = "hyper-shell:home";

/// The key of the overlay's keyboard hold (`ShellState.holdKeyboard(screen, "homeOverlay", takesKeyboard)`).
pub const KEYBOARD_HOLD: &str = "homeOverlay";

/// The home overlay of one screen: overlay layer, all anchors, exclusive zone -1, namespace `hyper-shell:home`,
/// transparent; keyboard exclusive while it takes the keyboard, else none; input region `inputRect` minus the on-screen
/// keyboard's rect (floored, ceiled); mapped only while it has something to show (each drag maps it anew, so it stacks
/// above all apps' window).
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct HomeOverlayWindow {
    pub window: LayerWindow,
    pub profile: Rc<ScreenProfile>,
    /// Everything the window shows and does.
    pub overlay: Rc<HomeOverlay>,
    /// The surface the window holds the keyboard on, from its last keyboard enter (none before it and after its
    /// keyboard leave). Inside the compositor the window has no `wl_surface` (`Window::surface` is none: it is one of
    /// HyperWM's elements), and this is the surface HyperTK names in the window's key events, so the dev hooks' played
    /// keys (`home key`) name it too.
    keyboard_surface: Rc<RefCell<Option<Proxy>>>,
    _keyboard_enter: Subscription,
}

impl HomeOverlayWindow {
    /// The window of a screen (with its own profile; `home` gives the toast's messages).
    pub fn new(
        shell: &Shell,
        home: &Rc<Home>,
        screen: &Screen,
    ) -> Result<Rc<HomeOverlayWindow>, hypertk::Error> {
        let _ = home;
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(profile.screen.name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        let overlay = HomeOverlay::new(shell, profile.clone(), &window.content_item());
        {
            let keyboard = overlay.keyboard.clone();
            window.props().keyboard.bind(move || keyboard.get());
        }
        {
            let region = overlay.input_region.clone();
            window.window().input_region().bind(move || {
                Some(region.with(|rects| rects.iter().map(crate::core::item_rect).collect()))
            });
        }
        {
            let visible = overlay.visible.clone();
            window.visible().bind(move || visible.get());
        }
        let keyboard_surface: Rc<RefCell<Option<Proxy>>> = Rc::new(RefCell::new(None));
        let keyboard_enter = {
            let keyboard_surface = keyboard_surface.clone();
            window.window().on_input(move |_, event| match event {
                InputEvent::KeyboardEnter { surface, .. } => {
                    *keyboard_surface.borrow_mut() = Some(surface.clone());
                }
                InputEvent::KeyboardLeave { .. } => {
                    keyboard_surface.borrow_mut().take();
                }
                _ => {}
            })
        };
        Ok(Rc::new(HomeOverlayWindow {
            window,
            profile,
            overlay,
            keyboard_surface,
            _keyboard_enter: keyboard_enter,
        }))
    }

    /// The surface the window's key events name: its `wl_surface`, or inside the compositor the surface of its last
    /// keyboard enter; none while it has neither.
    pub fn key_surface(&self) -> Option<Proxy> {
        self.window
            .window()
            .surface()
            .and_then(|surface| surface.proxy())
            .or_else(|| self.keyboard_surface.borrow().clone())
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// What HomeOverlayWindow.qml's `PanelWindow` holds, on the window's content item, bottom to top: the spring-loaded
/// desktop (clipped to the windows' cutout), the window's pointer, the drop target bar, the folder panel of the
/// desktop or the dock, the item menu, the dragged icon, the uninstall dialog and the toast. The window binds its
/// visibility, keyboard focus and input region to `visible`, `keyboard` and `input_region`.
#[allow(
    dead_code,
    reason = "the QML component's members (docs/SHELL-P3.md) and the elements it keeps; not every member has a reader yet"
)]
pub struct HomeOverlay {
    pub item: Item,
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `dragHere`, `desktopShown`, `folderHere`, `dialogHere`, `menuHere`.
    pub drag_here: Memo<bool>,
    pub desktop_shown: Memo<bool>,
    pub folder_here: Memo<bool>,
    pub dialog_here: Memo<bool>,
    pub menu_here: Memo<bool>,
    /// `drawerState`, `drawerOpen`.
    pub drawer_state: Memo<DrawerState>,
    pub drawer_open: Memo<bool>,
    /// `feeding`: this window's pointer feeds the drag (an item lifted out of the folder panel here).
    pub feeding: Prop<bool>,
    /// `inputRect`: where the window takes input, in its coordinates.
    pub input_rect: Memo<Rect>,
    /// The input region: `inputRect` minus `keyboardRect`, as rectangles.
    pub input_region: Memo<Vec<Rect>>,
    /// `takesKeyboard`.
    pub takes_keyboard: Memo<bool>,
    /// `WlrLayershell.keyboardFocus`.
    pub keyboard: Memo<KeyboardInteractivity>,
    /// `visible`.
    pub visible: Memo<bool>,
    /// `pressCell`, `pressTouch`, `pressButton === Qt.RightButton`, `pressAt`.
    pub press_cell: Prop<String>,
    pub press_touch: Prop<bool>,
    pub press_right: Prop<bool>,
    pub press_at: Prop<Point>,
    /// `menuFromDrag`, `menuFromKeyboard`.
    pub menu_from_drag: Prop<bool>,
    pub menu_from_keyboard: Prop<bool>,
    /// `keyboardRect`.
    pub keyboard_rect: Memo<Rect>,
    /// `desktopGrid` (`springGrid`, mode spring-loaded).
    pub desktop_grid: Rc<DesktopGrid>,
    pub folder_panel: Rc<FolderPanel>,
    pub item_menu: Rc<ItemMenu>,
    pub drop_bar: Rc<DropTargetBar>,
    pub drag_view: Rc<DragView>,
    pub dialog: Rc<UninstallDialog>,
    pub toast: Rc<HomeToast>,
    shell: Shell,
    drag: Rc<DragController>,
    this: Weak<HomeOverlay>,
    /// `springLayer` with its `used`, the wallpaper's `Loader`.
    spring_layer: ClippingRectangle,
    used: Prop<bool>,
    wallpaper: Loader,
    /// The `MouseArea` and the `touchWatch`.
    pointer: PointHandler,
    touch_watch: PointHandler,
    /// Whether the window's pointer is a finger now (`touchWatch.active`).
    touch_down: Cell<bool>,
}

/// `inputRect` minus the keyboard's rect (`Region` with an `Intersection.Subtract` child: x and y floored, width and
/// height ceiled), as the rectangles that are left; none for an empty input rect.
pub fn subtract_rect(input: &Rect, keyboard: &Rect) -> Vec<Rect> {
    if input.width <= 0.0 || input.height <= 0.0 {
        return Vec::new();
    }
    let cut = Rect::new(
        keyboard.x.floor(),
        keyboard.y.floor(),
        keyboard.width.ceil(),
        keyboard.height.ceil(),
    );
    let left = input.x.max(cut.x);
    let top = input.y.max(cut.y);
    let right = (input.x + input.width).min(cut.x + cut.width);
    let bottom = (input.y + input.height).min(cut.y + cut.height);
    if cut.width <= 0.0 || cut.height <= 0.0 || left >= right || top >= bottom {
        return vec![*input];
    }
    let input_right = input.x + input.width;
    let input_bottom = input.y + input.height;
    [
        Rect::new(input.x, input.y, input.width, top - input.y),
        Rect::new(input.x, bottom, input.width, input_bottom - bottom),
        Rect::new(input.x, top, left - input.x, bottom - top),
        Rect::new(right, top, input_right - right, bottom - top),
    ]
    .into_iter()
    .filter(|rect| rect.width > 0.0 && rect.height > 0.0)
    .collect()
}

impl HomeOverlay {
    /// The overlay on a window's content item (`root`).
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>, root: &Item) -> Rc<HomeOverlay> {
        let drag = shell.drag_controller.clone();
        let state = shell.shell_state.clone();
        let folders = shell.folder_state.clone();
        let screen_name = profile.screen.name.clone();

        // content: the item that takes the keys.
        let item = Item::new();
        item.set_debug_name("HomeOverlay.content");
        root.add_child(&item);
        item.anchors().fill(Some(root));
        item.focus().set(true);

        let drag_here = {
            let (drag, screen_name) = (drag.clone(), screen_name.clone());
            Memo::new(move || drag.active.get() && drag.screen.with(|on| *on == screen_name))
        };
        let desktop_shown = {
            let (drag, screen_name) = (drag.clone(), screen_name.clone());
            Memo::new(move || {
                drag.desktop_visible.get() && drag.desktop_screen.with(|on| *on == screen_name)
            })
        };
        let folder_here = {
            let (folders, screen_name) = (folders.clone(), screen_name.clone());
            Memo::new(move || {
                folders.is_open.get()
                    && folders.screen.with(|on| *on == screen_name)
                    && folders.host.get() != Some(FolderHost::AllApps)
            })
        };
        let drawer_state = {
            let (state, screen_name) = (state.clone(), screen_name.clone());
            Memo::new(move || state.drawer_state(&screen_name))
        };
        let drawer_open = {
            let drawer_state = drawer_state.clone();
            Memo::new(move || {
                matches!(
                    drawer_state.get(),
                    DrawerState::Opening | DrawerState::Open | DrawerState::Dragging
                )
            })
        };
        let drawer_progress = {
            let (state, screen_name) = (state.clone(), screen_name.clone());
            Memo::new(move || {
                state
                    .drawer_progress
                    .with(|all| all.get(&screen_name).copied().unwrap_or(0.0))
            })
        };
        let feeding = Prop::new(false);
        let keyboard_rect = profile.keyboard_rect.clone();
        // All apps' icon size: the folder panel draws its apps as all apps does.

        // Launcher3's spring-loaded home screen over the windows, in the windows' cutout.
        let spring_layer = ClippingRectangle::new();
        spring_layer.set_debug_name("HomeOverlay.springLayer");
        item.add_child(&spring_layer);
        let cutout = {
            let (profile, progress) = (profile.clone(), drawer_progress.clone());
            Memo::new(move || profile.drawer_geometry(progress.get()).windows)
        };
        {
            let cutout = cutout.clone();
            spring_layer.x.bind(move || cutout.get().x as f32);
        }
        {
            let cutout = cutout.clone();
            spring_layer.y.bind(move || cutout.get().y as f32);
        }
        {
            let cutout = cutout.clone();
            spring_layer.width.bind(move || cutout.get().width as f32);
        }
        {
            let cutout = cutout.clone();
            spring_layer.height.bind(move || cutout.get().height as f32);
        }
        {
            let profile = profile.clone();
            spring_layer
                .radius
                .bind(move || profile.cutout_radius.get() as f32);
        }
        spring_layer.color.set(Color::TRANSPARENT);
        {
            let shown = desktop_shown.clone();
            spring_layer
                .opacity
                .bind(move || if shown.get() { 1.0 } else { 0.0 });
        }
        spring_layer
            .opacity
            .behavior(Anim::duration_ms(drag_motion::LIFT_MS as u64));
        {
            let opacity = spring_layer.opacity.clone();
            spring_layer.visible.bind(move || opacity.get() > 0.0);
        }
        let used = Prop::new(false);
        let weak_shell = Rc::downgrade(shell);
        let wallpaper = Loader::with_component(Component::new(move || {
            let Some(shell) = weak_shell.upgrade() else {
                return Item::new();
            };
            let view = WallpaperView::new(&shell);
            let item = view.item.clone();
            item.scope().on_drop(move || drop(view));
            item
        }));
        spring_layer.add_child(&wallpaper);
        let place_in_window = |child: &Item| {
            let layer = spring_layer.item.clone();
            let x = layer.x.clone();
            child.x.bind(move || -x.get());
            let y = layer.y.clone();
            child.y.bind(move || -y.get());
            let width = root.width.clone();
            child.width.bind(move || width.get());
            let height = root.height.clone();
            child.height.bind(move || height.get());
        };
        place_in_window(&wallpaper);
        {
            let used = used.clone();
            wallpaper.active.bind(move || used.get());
        }
        let desktop_grid = DesktopGrid::new(shell, profile.clone());
        spring_layer.add_child(&desktop_grid.item);
        place_in_window(&desktop_grid.item);
        desktop_grid.mode.set(GridMode::SpringLoaded);

        // The window's pointer: the folder panel's presses and the drag of an item lifted out of it.
        let pointer_area = Item::new();
        pointer_area.set_debug_name("HomeOverlay.pointer");
        item.add_child(&pointer_area);
        pointer_area.anchors().fill(Some(&item));
        let pointer = PointHandler::new(&pointer_area);
        pointer.exclusive.set(true);
        pointer.accepted_devices.set(DeviceSet::ALL);
        pointer.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Secondary),
        );
        {
            let (folder_here, feeding) = (folder_here.clone(), feeding.clone());
            pointer
                .enabled
                .bind(move || folder_here.get() || feeding.get());
        }

        // At the top of what the drag is over: all apps' area while all apps is more than half open (where its search
        // field stood, under the dock in portrait), else the windows' area, as Launcher3's bar stands at the top of the
        // screen over the home screen and over all apps alike.
        let drop_bar = DropTargetBar::new(shell, profile.clone());
        item.add_child(&drop_bar.item);
        drop_bar.item.anchors().fill(Some(&item));
        {
            let (profile, progress) = (profile.clone(), drawer_progress.clone());
            drop_bar.area.bind(move || {
                let progress = progress.get();
                let geometry = profile.drawer_geometry(progress);
                if progress >= 0.5 {
                    geometry.drawer
                } else {
                    geometry.windows
                }
            });
        }

        let folder_panel = FolderPanel::new(shell, profile.clone(), FolderHost::Desktop);
        item.add_child(&folder_panel.item);
        folder_panel.item.anchors().fill(Some(&item));
        {
            let (folder_here, folders) = (folder_here.clone(), folders.clone());
            folder_panel.host.bind(move || {
                if folder_here.get() {
                    folders.host.get().unwrap_or(FolderHost::Desktop)
                } else {
                    FolderHost::Desktop
                }
            });
        }
        {
            let (folder_here, folders) = (folder_here.clone(), folders.clone());
            folder_panel.folder_id.bind(move || {
                if folder_here.get() {
                    folders.folder_id.get()
                } else {
                    String::new()
                }
            });
        }
        {
            let folders = folders.clone();
            folder_panel
                .anchor_rect
                .bind(move || folders.anchor_rect.get());
        }
        {
            let work_area = profile.work_area.clone();
            folder_panel.area.bind(move || work_area.get());
        }
        {
            let icons = desktop_grid.icons.clone();
            folder_panel
                .icon_size
                .bind(move || icons.with(|icons| icons.icon_size));
        }
        folder_panel.label_lines.set(1);
        {
            let (layout, profile) = (desktop_grid.layout.clone(), profile.clone());
            folder_panel.max_columns.bind(move || {
                folder_preview::max_panel_grid(
                    layout.with(|layout| layout.columns),
                    profile.large_screen.get(),
                )
                .columns
            });
        }
        {
            let (layout, profile) = (desktop_grid.layout.clone(), profile.clone());
            folder_panel.max_rows.bind(move || {
                folder_preview::max_panel_grid(
                    layout.with(|layout| layout.columns),
                    profile.large_screen.get(),
                )
                .rows
            });
        }

        let item_menu = ItemMenu::new(shell, profile.clone());
        item.add_child(&item_menu.item);
        item_menu.item.anchors().fill(Some(&item));
        {
            let inset = profile.keyboard_inset.clone();
            item_menu.reserved_bottom.bind(move || inset.get());
        }

        let drag_view = DragView::new(shell, profile.clone());
        item.add_child(&drag_view.item);
        drag_view.item.anchors().fill(Some(&item));

        let dialog = UninstallDialog::new(shell, profile.clone());
        item.add_child(&dialog.item);
        dialog.item.anchors().fill(Some(&item));
        {
            let work_area = profile.work_area.clone();
            dialog.area.bind(move || work_area.get());
        }

        let toast = HomeToast::new(shell, profile.clone());
        item.add_child(&toast.item);
        toast.item.anchors().fill(Some(&item));
        {
            let work_area = profile.work_area.clone();
            toast.area.bind(move || work_area.get());
        }

        // Whether the press under way is a finger's (the mouse events above are synthesized from it); it watches only.
        let watch_area = Item::new();
        watch_area.set_debug_name("HomeOverlay.touchWatch");
        item.add_child(&watch_area);
        watch_area.anchors().fill(Some(&item));
        let touch_watch = PointHandler::new(&watch_area);
        touch_watch.accepted_devices.set(DeviceSet::TOUCH);

        let dialog_here = dialog.shown.clone();
        let menu_here = item_menu.opened.read_only();
        let menu_from_drag = Prop::new(false);
        let menu_from_keyboard = Prop::new(false);
        let input_rect = {
            let (dialog_here, feeding, menu_here, drag_here, folder_here) = (
                dialog_here.clone(),
                feeding.clone(),
                menu_here.clone(),
                drag_here.clone(),
                folder_here.clone(),
            );
            let (width, height) = (root.width.clone(), root.height.clone());
            let (work_area, panel_rect) =
                (profile.work_area.clone(), folder_panel.panel_rect.clone());
            Memo::new(move || {
                if dialog_here.get() || feeding.get() || (menu_here.get() && !drag_here.get()) {
                    return Rect::new(0.0, 0.0, f64::from(width.get()), f64::from(height.get()));
                }
                if drag_here.get() || !folder_here.get() {
                    return Rect::default();
                }
                let area = work_area.get();
                let panel = panel_rect.get();
                let left = area.x.min(panel.x);
                let top = area.y.min(panel.y);
                Rect::new(
                    left,
                    top,
                    (area.x + area.width).max(panel.x + panel.width) - left,
                    (area.y + area.height).max(panel.y + panel.height) - top,
                )
            })
        };
        let input_region = {
            let (input_rect, keyboard_rect) = (input_rect.clone(), keyboard_rect.clone());
            Memo::new(move || subtract_rect(&input_rect.get(), &keyboard_rect.get()))
        };
        let takes_keyboard = {
            let (folder_here, dialog_here, menu_here, menu_from_keyboard, drag_here, drawer_open) = (
                folder_here.clone(),
                dialog_here.clone(),
                menu_here.clone(),
                menu_from_keyboard.clone(),
                drag_here.clone(),
                drawer_open.clone(),
            );
            Memo::new(move || {
                (folder_here.get()
                    || dialog_here.get()
                    || (menu_here.get() && menu_from_keyboard.get() && !drag_here.get()))
                    && !drawer_open.get()
            })
        };
        let keyboard = {
            let takes_keyboard = takes_keyboard.clone();
            Memo::new(move || {
                if takes_keyboard.get() {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::None
                }
            })
        };
        let visible = {
            let (
                drag_here,
                desktop_shown,
                folder_here,
                dialog_here,
                menu_here,
                toast_shown,
                view_visible,
            ) = (
                drag_here.clone(),
                desktop_shown.clone(),
                folder_here.clone(),
                dialog_here.clone(),
                menu_here.clone(),
                toast.shown.clone(),
                drag_view.visible.clone(),
            );
            Memo::new(move || {
                drag_here.get()
                    || desktop_shown.get()
                    || folder_here.get()
                    || dialog_here.get()
                    || menu_here.get()
                    || toast_shown.get()
                    || view_visible.get()
            })
        };

        let overlay = Rc::new_cyclic(|this| HomeOverlay {
            item,
            screen_name,
            drag_here,
            desktop_shown,
            folder_here,
            dialog_here,
            menu_here,
            drawer_state,
            drawer_open,
            feeding,
            input_rect,
            input_region,
            takes_keyboard,
            keyboard,
            visible,
            press_cell: Prop::new(String::new()),
            press_touch: Prop::new(false),
            press_right: Prop::new(false),
            press_at: Prop::new(Point::default()),
            menu_from_drag,
            menu_from_keyboard,
            keyboard_rect,
            desktop_grid,
            folder_panel,
            item_menu,
            drop_bar,
            drag_view,
            dialog,
            toast,
            profile,
            shell: shell.clone(),
            drag,
            this: this.clone(),
            spring_layer,
            used,
            wallpaper,
            pointer,
            touch_watch,
            touch_down: Cell::new(false),
        });
        overlay.connect();
        overlay
    }

    /// The handlers: `onXChanged`, the `Connections`, the pointer's, and `Component.onCompleted`/`onDestruction`.
    fn connect(self: &Rc<Self>) {
        let scope = self.item.scope();
        let weak = self.this.clone();
        let with = |f: fn(&HomeOverlay)| {
            let weak: Weak<HomeOverlay> = weak.clone();
            move || {
                if let Some(overlay) = weak.upgrade() {
                    f(&overlay);
                }
            }
        };
        let mut subscriptions: Vec<Subscription> = Vec::new();
        // onDesktopShownChanged, springGrid's onLayoutChanged and onPlacementsChanged.
        {
            let f = with(HomeOverlay::publish_desktop);
            subscriptions.push(self.desktop_shown.on_change(move |_| f()));
            let f = with(HomeOverlay::publish_desktop);
            subscriptions.push(self.desktop_grid.layout.on_change(move |_| f()));
            let f = with(HomeOverlay::publish_desktop);
            subscriptions.push(self.desktop_grid.placements.on_change(move |_| f()));
        }
        // onTakesKeyboardChanged: at home the desktop keeps the keyboard under it (ShellState.keyboardHolds).
        {
            let f = with(HomeOverlay::takes_keyboard_changed);
            subscriptions.push(self.takes_keyboard.on_change(move |_| f()));
        }
        // onVisibleChanged
        {
            let weak = weak.clone();
            subscriptions.push(self.visible.on_change(move |&visible| {
                if let Some(overlay) = weak.upgrade()
                    && !visible
                {
                    overlay.feeding.set(false);
                    overlay.press_cell.set(String::new());
                }
            }));
        }
        // springLayer.onVisibleChanged: used once shown.
        {
            let used = self.used.clone();
            subscriptions.push(self.spring_layer.visible.on_change(move |&visible| {
                if visible {
                    used.set(true);
                }
            }));
        }
        // Connections { target: DragController }
        {
            let weak = weak.clone();
            subscriptions.push(self.drag.pre_drag_started.connect(move |screen| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.pre_drag_started(screen);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.drag.drag_started.connect(move |screen| {
                if let Some(overlay) = weak.upgrade()
                    && *screen == overlay.screen_name
                {
                    overlay.item_menu.close();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.drag.ended.connect(move |screen| {
                if let Some(overlay) = weak.upgrade()
                    && *screen == overlay.screen_name
                {
                    overlay.feeding.set(false);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.drag.no_room.connect(move |screen| {
                if let Some(overlay) = weak.upgrade()
                    && *screen == overlay.screen_name
                {
                    overlay.toast.show("No more room on the desktop");
                }
            }));
        }
        // Connections { target: itemMenu }
        {
            let weak = weak.clone();
            subscriptions.push(self.item_menu.launched.connect(move |()| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.shell.folder_state.close();
                    overlay.shell.shell_state.close_all();
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.item_menu.closed.connect(move |()| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.menu_from_drag.set(false);
                    overlay.menu_from_keyboard.set(false);
                }
            }));
        }
        // The compositor's overview opened on this screen (embedded): the item menu and this screen's folder close.
        {
            let weak = weak.clone();
            subscriptions.push(
                self.shell
                    .home_overlay_close
                    .connect(move |screen: &String| {
                        if let Some(overlay) = weak.upgrade()
                            && *screen == overlay.screen_name
                        {
                            overlay.item_menu.close();
                            if overlay.shell.folder_state.screen.get_untracked()
                                == overlay.screen_name
                            {
                                overlay.shell.folder_state.close();
                            }
                        }
                    }),
            );
        }
        // A dock item's popup (Modules/Dock/Dock.qml), drawn here.
        {
            let weak = weak.clone();
            subscriptions.push(self.shell.shell_state.item_menu_requested.connect(
                move |request: &ItemMenuRequest| {
                    if let Some(overlay) = weak.upgrade()
                        && request.screen == overlay.screen_name
                        && request.source.host == "dock"
                    {
                        overlay.open_menu(&request.item, &request.source);
                    }
                },
            ));
        }
        // The keyboard goes back to the window when the folder's name is left.
        {
            let weak = weak.clone();
            subscriptions.push(self.folder_panel.name_field.active_focus().on_change(
                move |&active| {
                    if let Some(overlay) = weak.upgrade()
                        && !active
                        && overlay.takes_keyboard.get_untracked()
                    {
                        overlay.item.force_active_focus();
                    }
                },
            ));
        }
        // A finger played on the overlay by IPC (HYPER_SHELL_DEV=1, Modules/Home/Home.qml), where it takes input.
        {
            let weak = weak.clone();
            subscriptions.push(self.shell.shell_state.drawer_pointer_played.connect(
                move |played| {
                    if let Some(overlay) = weak.upgrade() {
                        overlay.played(played);
                    }
                },
            ));
        }
        // The folder panel's signals.
        {
            let weak = weak.clone();
            subscriptions.push(self.folder_panel.launch.connect(move |item_id| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.launch_item(item_id);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.folder_panel.long_pressed.connect(
                move |(item_id, x, y, _)| {
                    if let Some(overlay) = weak.upgrade() {
                        overlay.begin_folder_drag(item_id, *x, *y, true, true);
                    }
                },
            ));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.folder_panel.close_requested.connect(move |()| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.shell.folder_state.close();
                }
            }));
        }
        // The MouseArea.
        {
            let weak = weak.clone();
            subscriptions.push(self.pointer.pressed.connect(move |point: &PointEvent| {
                let Some(overlay) = weak.upgrade() else {
                    return;
                };
                // HyperWM turns a finger resting half a second into a right click, cancelling the touch first: the
                // long press of a folder's app and the drag after it would end there. Its `cancellongpress`
                // dispatcher keeps the touch.
                overlay
                    .shell
                    .services
                    .hyperwm
                    .dispatch(CANCEL_LONG_PRESS_DISPATCH);
                let touch = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus)
                    || overlay.touch_down.get();
                let right = point.buttons.contains(Button::Secondary)
                    && !point.buttons.contains(Button::Primary);
                let at = point.window_position;
                overlay.pointer_press(f64::from(at.x), f64::from(at.y), now_ms(), touch, right);
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.pointer.moved.connect(move |point: &PointEvent| {
                if let Some(overlay) = weak.upgrade() {
                    let at = point.window_position;
                    overlay.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.pointer.released.connect(move |point: &PointEvent| {
                if let Some(overlay) = weak.upgrade() {
                    let at = point.window_position;
                    overlay.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(self.pointer.canceled.connect(move |()| {
                if let Some(overlay) = weak.upgrade() {
                    overlay.pointer_cancel();
                }
            }));
        }
        // touchWatch.onActiveChanged
        {
            let weak = weak.clone();
            subscriptions.push(self.touch_watch.active.on_change(move |&active| {
                let Some(overlay) = weak.upgrade() else {
                    return;
                };
                overlay.touch_down.set(active);
                if active {
                    overlay
                        .shell
                        .services
                        .hyperwm
                        .dispatch(CANCEL_LONG_PRESS_DISPATCH);
                }
            }));
        }
        // Keys.onPressed
        {
            let weak = weak.clone();
            subscriptions.push(self.item.on_key(move |event| {
                weak.upgrade()
                    .is_some_and(|overlay| overlay.handle_key(event))
            }));
        }
        for subscription in subscriptions {
            scope.add(subscription);
        }
        // Component.onDestruction
        {
            let (state, drag, screen) = (
                self.shell.shell_state.clone(),
                self.drag.clone(),
                self.screen_name.clone(),
            );
            scope.on_drop(move || {
                state.hold_keyboard(&screen, KEYBOARD_HOLD, false);
                drag.publish_zone(&screen, Zone::Desktop(None));
                drag.publish_zone(&screen, Zone::DesktopGrid(None));
            });
        }
        // Component.onCompleted
        self.publish_desktop_grid();
    }

    /// `onTakesKeyboardChanged`.
    fn takes_keyboard_changed(&self) {
        let takes = self.takes_keyboard.get_untracked();
        self.shell
            .shell_state
            .hold_keyboard(&self.screen_name, KEYBOARD_HOLD, takes);
        if takes {
            self.item.force_active_focus();
        }
    }

    /// `onPreDragStarted(screen)`: the popup of a desktop item, or of an app in a folder shown here, comes with its long
    /// press; others' popups are their own windows'.
    fn pre_drag_started(&self, screen: &str) {
        if screen != self.screen_name {
            return;
        }
        let Some(source) = self.drag.source.get_untracked() else {
            return;
        };
        if source.container == Container::Desktop
            || (source.container == Container::Folder && source.host != Container::AllApps)
        {
            let Some(item) = self.drag.item.get_untracked() else {
                return;
            };
            let menu_item = menu_item_of(&item);
            let menu_source = MenuSource {
                container: source.container.as_str().to_owned(),
                host: source.host.as_str().to_owned(),
                output: source.output.clone(),
                index: source.index.unwrap_or(-1) as i32,
                rect: source.rect.unwrap_or_default(),
                from_keyboard: !self.drag.from_touch.get_untracked(),
                pre_drag: true,
                ..MenuSource::default()
            };
            self.open_menu(&menu_item, &menu_source);
        } else {
            self.item_menu.close();
        }
    }

    /// `openMenu(item, source)`: the item's popup with its actions for where it is (`homeDesktop.menuActions`), next to
    /// its icon. The drag's pre-drag passes its item and source as a `MenuItem` and `MenuSource` (`pre_drag` true,
    /// `from_keyboard` `!DragController.fromTouch`); the dock's request passes its own.
    pub fn open_menu(&self, item: &MenuItem, source: &MenuSource) {
        let home_items = &self.shell.home_items;
        let resolved = if item.id.is_empty() {
            None
        } else {
            hypertk::untracked(|| home_items.resolve(&item.id))
        };
        let kind = resolved.as_ref().map_or_else(
            || {
                if item.kind == "folder" {
                    Kind::Folder
                } else {
                    Kind::App
                }
            },
            |resolved| resolved.kind,
        );
        let app = resolved
            .as_ref()
            .map_or_else(|| item.app.clone(), |resolved| resolved.app.clone());
        let entry = if kind == Kind::App {
            hypertk::untracked(|| home_items.entry_of(&app))
        } else {
            None
        };
        let container = Container::from_name(&source.container);
        // The dock's entry (Modules/Dock/dockModel.js build): pinned or only running, with its windows.
        let dock_entry = if container == Container::Dock {
            source.dock_entry.clone()
        } else {
            None
        };
        let windows: Vec<_> = dock_entry
            .as_ref()
            .map(|entry| {
                entry
                    .windows
                    .iter()
                    .map(|window| window.toplevel.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut actions: Vec<MenuAction> = Vec::new();
        let action = |label: &str, icon: &str, run: Rc<dyn Fn()>| MenuAction {
            label: label.to_owned(),
            icon: icon.to_owned(),
            run: Some(run),
            ..MenuAction::default()
        };
        for id in hyper_shell_logic::home::home_desktop::menu_actions(kind, container) {
            match id {
                "remove" => {
                    let (home_items, id) = (home_items.clone(), item.id.clone());
                    actions.push(action(
                        if container == Container::Folder {
                            "Remove from folder"
                        } else {
                            "Remove from desktop"
                        },
                        "close",
                        Rc::new(move || home_items.remove(&id)),
                    ));
                }
                "dock" if dock_entry.is_some() => {
                    // "Remove from dock" takes this item away (Launcher3's Remove of a hotseat item); "Keep in dock"
                    // adds an item for a running app.
                    let dock_entry = dock_entry.clone().expect("checked");
                    let pinned = dock_entry.pinned;
                    let (home_items, entry_id) = (
                        home_items.clone(),
                        entry.as_ref().map(|entry| entry.id().to_owned()),
                    );
                    actions.push(action(
                        if pinned {
                            "Remove from dock"
                        } else {
                            "Keep in dock"
                        },
                        if pinned { "keep_off" } else { "keep" },
                        Rc::new(move || {
                            if pinned && !dock_entry.id.is_empty() {
                                home_items.remove(&dock_entry.id);
                            } else {
                                home_items.toggle_dock_app(
                                    entry_id.as_deref().unwrap_or(&dock_entry.app_id),
                                );
                            }
                        }),
                    ));
                }
                "newWindow" => {
                    if let Some(entry) = &entry {
                        let (home_items, entry, screen) =
                            (home_items.clone(), entry.clone(), self.screen_name.clone());
                        actions.push(MenuAction {
                            launches: true,
                            ..action(
                                "New window",
                                "open_in_new",
                                Rc::new(move || home_items.launch_new(&entry, None, &screen)),
                            )
                        });
                    }
                }
                "closeWindows" => {
                    if !windows.is_empty() {
                        let label = if windows.len() > 1 {
                            "Close all windows"
                        } else {
                            "Close window"
                        };
                        let windows = windows.clone();
                        actions.push(action(
                            label,
                            "close",
                            Rc::new(move || windows.iter().for_each(|window| window.close())),
                        ));
                    }
                }
                "removeFromDock" => {
                    let (home_items, id) = (home_items.clone(), item.id.clone());
                    actions.push(action(
                        "Remove from dock",
                        "keep_off",
                        Rc::new(move || home_items.remove(&id)),
                    ));
                }
                "dock" => {
                    let in_dock = hypertk::untracked(|| home_items.is_app_in_dock(&app));
                    let (home_items, app) = (home_items.clone(), app.clone());
                    actions.push(action(
                        if in_dock {
                            "Remove from dock"
                        } else {
                            "Keep in dock"
                        },
                        if in_dock { "keep_off" } else { "keep" },
                        Rc::new(move || home_items.toggle_dock_app(&app)),
                    ));
                }
                "rename" => {
                    let rect = source.rect;
                    let host = if container == Container::Dock {
                        FolderHost::Dock
                    } else {
                        FolderHost::Desktop
                    };
                    let (weak, id) = (self.this.clone(), item.id.clone());
                    actions.push(action(
                        "Rename",
                        "edit",
                        Rc::new(move || {
                            let Some(overlay) = weak.upgrade() else {
                                return;
                            };
                            if overlay.shell.folder_state.open(
                                &overlay.screen_name,
                                &id,
                                host,
                                rect,
                            ) {
                                overlay.focus_name_later();
                            }
                        }),
                    ));
                }
                "entry" => {
                    if let Some(entry) = &entry {
                        for desktop_action in &entry.entry().actions {
                            let (home_items, entry, action_id, screen) = (
                                home_items.clone(),
                                entry.clone(),
                                desktop_action.id.clone(),
                                self.screen_name.clone(),
                            );
                            actions.push(MenuAction {
                                icon_name: desktop_action.icon.clone().unwrap_or_default(),
                                launches: true,
                                ..action(
                                    &desktop_action.name,
                                    "open_in_new",
                                    Rc::new(move || {
                                        home_items.launch(&entry, Some(&action_id), &screen)
                                    }),
                                )
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        let title = if kind == Kind::Folder {
            [
                resolved
                    .as_ref()
                    .map(|resolved| resolved.name.clone())
                    .unwrap_or_default(),
                item.name.clone(),
                "Unnamed folder".to_owned(),
            ]
        } else {
            [
                entry
                    .as_ref()
                    .map(|entry| entry.name().to_owned())
                    .unwrap_or_default(),
                item.name.clone(),
                app.clone(),
            ]
        }
        .into_iter()
        .find(|title| !title.is_empty())
        .unwrap_or_default();
        self.item_menu.title.set(title);
        // Beside a dock on the right edge, towards the screen's middle; elsewhere below or above the item.
        let vertical = hypertk::untracked(|| self.profile.dock_vertical.get());
        self.item_menu
            .side
            .set(if container == Container::Dock && vertical {
                MenuSide::Start
            } else {
                MenuSide::Auto
            });
        self.item_menu.open(actions, source.rect, false);
        self.menu_from_drag.set(source.pre_drag);
        self.menu_from_keyboard.set(source.from_keyboard);
    }

    /// `Qt.callLater(() => folderPanel.nameField.forceActiveFocus())`.
    fn focus_name_later(&self) {
        let weak = self.this.clone();
        let focus = move || {
            if let Some(overlay) = weak.upgrade() {
                overlay.folder_panel.name_field.force_active_focus();
            }
        };
        match hypertk::core::EventLoop::current() {
            Some(event_loop) => event_loop.add_idle(focus).detach(),
            None => focus(),
        }
    }

    /// `launchItem(itemId)`: an app of the folder starts; the folder and every overlay close.
    pub fn launch_item(&self, item_id: &str) {
        let home_items = &self.shell.home_items;
        let entry = match hypertk::untracked(|| home_items.item(item_id)) {
            Some(hyper_shell_logic::core::home_items::Item::App { app }) => {
                hypertk::untracked(|| home_items.entry_of(&app))
            }
            _ => None,
        };
        let Some(entry) = entry else {
            return;
        };
        home_items.launch(&entry, None, &self.screen_name);
        self.shell.folder_state.close();
        self.shell.shell_state.close_all();
    }

    /// `beginFolderDrag(itemId, x, y, touch, withPopup)`: lifts an app of the folder panel here (this window feeds the
    /// drag from then on); whether it began.
    pub fn begin_folder_drag(
        &self,
        item_id: &str,
        x: f64,
        y: f64,
        touch: bool,
        with_popup: bool,
    ) -> bool {
        let home_items = &self.shell.home_items;
        let Some(hyper_shell_logic::core::home_items::Item::App { app }) =
            hypertk::untracked(|| home_items.item(item_id))
        else {
            return false;
        };
        let Some(index) = self
            .folder_panel
            .shown
            .get_untracked()
            .iter()
            .position(|entry| entry.id == item_id)
        else {
            return false;
        };
        let icon = self
            .folder_panel
            .to_screen(self.folder_panel.icon_rect_of(index as i32));
        let entry_name = hypertk::untracked(|| home_items.entry_of(&app))
            .map(|entry| entry.name().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| app.clone());
        let folders = &self.shell.folder_state;
        let source = hyper_shell_logic::core::drag_targets::Source {
            container: Container::Folder,
            host: Container::from_name(folders.host.get_untracked().map_or("", FolderHost::name)),
            output: self.screen_name.clone(),
            folder_id: folders.folder_id.get_untracked(),
            index: Some(hypertk::untracked(|| home_items.container_of(item_id)).index),
            rect: Some(icon),
            ..Default::default()
        };
        let ok = self.drag.begin(
            &self.screen_name,
            DragItem {
                id: item_id.to_owned(),
                kind: Kind::App,
                app,
                name: entry_name,
                items: Vec::new(),
            },
            source,
            x,
            y,
            icon.x - x,
            icon.y - y,
            icon.width,
            touch,
            with_popup,
        );
        if ok {
            self.feeding.set(true);
            self.folder_panel.pointer_cancel();
        }
        ok
    }

    /// `pointerPress(x, y, t, touch, button)`: `right_button` for the right button.
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, touch: bool, right_button: bool) {
        self.press_touch.set(touch);
        self.press_at.set(Point { x, y });
        self.press_right.set(right_button);
        self.press_cell.set(String::new());
        if !self.folder_here.get_untracked() || self.feeding.get_untracked() {
            return;
        }
        let cell = self.folder_panel.cell_at(x, y);
        self.press_cell.set(cell.clone());
        // A right click on a folder's app opens its popup as a long press does (and may drag it from there).
        if right_button {
            if !cell.is_empty() {
                self.begin_folder_drag(&cell, x, y, false, true);
            } else if !self.folder_panel.inside_panel(x, y) {
                self.shell.folder_state.close();
            }
            return;
        }
        self.folder_panel.pointer_press(x, y, t, touch);
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        if self.feeding.get_untracked() {
            self.drag.move_to(x, y, t);
            return;
        }
        if self.press_right.get_untracked() || !self.folder_here.get_untracked() {
            return;
        }
        // A pointer dragging a folder's app past the slop drags it at once, without a popup (DragOptions.isMouseDrag).
        let at = self.press_at.get_untracked();
        let cell = self.press_cell.get_untracked();
        if !self.press_touch.get_untracked()
            && !cell.is_empty()
            && !self.drag.active.get_untracked()
            && (x - at.x).hypot(y - at.y)
                > hypertk::untracked(|| self.profile.dp(drag_motion::TOUCH_SLOP_DP))
            && self.begin_folder_drag(&cell, at.x, at.y, false, false)
        {
            self.drag.move_to(x, y, t);
            return;
        }
        self.folder_panel.pointer_move(x, y, t);
    }

    /// `pointerRelease(x, y, t)`.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        if self.feeding.get_untracked() {
            self.drag.release(x, y, t);
            return;
        }
        if self.folder_here.get_untracked() {
            self.folder_panel.pointer_release(x, y, t);
        }
    }

    /// `pointerCancel()`.
    pub fn pointer_cancel(&self) {
        if self.feeding.get_untracked() {
            self.drag.cancel();
            return;
        }
        self.folder_panel.pointer_cancel();
    }

    /// `onDrawerPointerPlayed(screen, surface, phase, x, y)`.
    fn played(&self, played: &PlayedPointer) {
        if played.screen != self.screen_name || played.surface != "home" {
            return;
        }
        let (x, y) = (played.x, played.y);
        match played.phase {
            PointerPhase::Press => {
                if self.dialog.shown.get_untracked()
                    || (self.item_menu.opened.get_untracked() && !self.drag_here.get_untracked())
                {
                    return;
                }
                self.pointer_press(x, y, now_ms(), true, false);
            }
            PointerPhase::Move => self.pointer_move(x, y, now_ms()),
            PointerPhase::Release => {
                if self.dialog.shown.get_untracked() && !self.feeding.get_untracked() {
                    self.dialog.play_tap(x, y);
                    return;
                }
                if self.item_menu.opened.get_untracked()
                    && !self.drag_here.get_untracked()
                    && !self.feeding.get_untracked()
                {
                    self.item_menu.play_tap(x, y);
                    return;
                }
                self.pointer_release(x, y, now_ms());
            }
            PointerPhase::Cancel => self.pointer_cancel(),
        }
    }

    /// `handleKey(event)`: the dialog first, then the popup, then the folder; whether the key was taken.
    pub fn handle_key(&self, event: &KeyEvent) -> bool {
        // `Keys.onPressed` hears presses (and the key-repeat's), never releases; HyperTK's key handlers get both.
        if !hypertk::focus::is_press(event) {
            return false;
        }
        if self.dialog.handle_key(event) {
            return true;
        }
        if self.item_menu.handle_key(event) {
            return true;
        }
        self.folder_here.get_untracked() && self.folder_panel.handle_key(event)
    }

    /// `showToast(key, name)`: "Uninstalling NAME needs authorization", "NAME is not yours to delete", "NAME could not
    /// be uninstalled".
    pub fn show_toast(&self, key: FailureMessage, name: &str) {
        self.toast.show(&match key {
            FailureMessage::NeedsAuthorization => {
                format!("Uninstalling {name} needs authorization")
            }
            FailureMessage::NotOwned => format!("{name} is not yours to delete"),
            FailureMessage::Failed => format!("{name} could not be uninstalled"),
        });
    }

    /// `publishDesktopGrid()`: the zone `desktopGrid`, always.
    pub fn publish_desktop_grid(&self) {
        self.drag.publish_zone(
            &self.screen_name,
            Zone::DesktopGrid(Some(DesktopGridZone {
                layout: self.desktop_grid.layout.get_untracked(),
                placements: self.desktop_grid.placements.get_untracked(),
            })),
        );
    }

    /// `publishDesktop()`: `desktopGrid`, and `desktop` while the desktop shows (else removed).
    pub fn publish_desktop(&self) {
        self.publish_desktop_grid();
        if !self.desktop_shown.get_untracked() {
            self.drag
                .publish_zone(&self.screen_name, Zone::Desktop(None));
            return;
        }
        let layout = self.desktop_grid.layout.get_untracked();
        self.drag.publish_zone(
            &self.screen_name,
            Zone::Desktop(Some(DesktopZone {
                icon_size: layout.icon_size,
                layout: Some(layout),
                placements: self.desktop_grid.placements.get_untracked(),
            })),
        );
    }
}

/// A drag item as the menu takes it.
fn menu_item_of(item: &DragItem) -> MenuItem {
    MenuItem {
        id: item.id.clone(),
        kind: item.kind.as_str().to_owned(),
        app: item.app.clone(),
        name: item.name.clone(),
        items: item.items.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::input::{KeyState, Keysym, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::core::drag_controller::DragPhase;
    use crate::core::drag_controller::testing::{SCREEN, in_dock, on_desktop, run_until, shell};
    use crate::core::shell_state::DockEntry;
    use crate::home::played_key::played_key;
    use crate::services::toplevels::{Toplevel, WindowSnapshot};

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    struct Fixture {
        shell: Shell,
        window: HeadlessWindow,
        overlay: Rc<HomeOverlay>,
    }

    fn fixture() -> Fixture {
        let shell = shell();
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let overlay = HomeOverlay::new(&shell, profile, &window.content_item());
        window.frame(ms(1000));
        Fixture {
            shell,
            window,
            overlay,
        }
    }

    fn key(f: &Fixture, keysym: Keysym) -> bool {
        let mut event = played_key(f.window.surface().clone(), keysym, ms(0));
        event.state = KeyState::Pressed;
        f.overlay.handle_key(&event)
    }

    /// A desktop folder of Terminal and Notes at (2, 1), opened on the overlay; its id.
    fn open_folder(f: &Fixture) -> String {
        let home = &f.shell.home_items;
        let a = home.place_app("org.example.Terminal", &on_desktop(2, 1));
        let b = home.place_app("org.example.Notes", &on_desktop(3, 1));
        let folder = home.create_folder(&a, &b);
        let rect = f.overlay.desktop_grid.icon_rect_of(&folder);
        assert!(
            f.shell
                .folder_state
                .open(SCREEN, &folder, FolderHost::Desktop, rect)
        );
        f.window.frames(ms(1016), ms(1500), ms(16));
        folder
    }

    #[test]
    fn the_input_region_leaves_the_keyboard_out() {
        let input = Rect::new(0.0, 0.0, 1280.0, 720.0);
        assert_eq!(subtract_rect(&input, &Rect::default()), [input]);
        assert!(subtract_rect(&Rect::default(), &Rect::new(0.0, 400.0, 1280.0, 320.0)).is_empty());
        // A keyboard across the bottom, its fractions floored and ceiled: the band above it is left.
        assert_eq!(
            subtract_rect(&input, &Rect::new(0.4, 400.6, 1279.2, 319.4)),
            [
                Rect::new(0.0, 0.0, 1280.0, 400.0),
                Rect::new(1280.0, 400.0, 0.0, 320.0)
            ]
            .into_iter()
            .filter(|rect| rect.width > 0.0)
            .collect::<Vec<_>>()
        );
        // A floating keyboard in the middle: four bands around it.
        assert_eq!(
            subtract_rect(&input, &Rect::new(400.0, 300.0, 200.0, 100.0)),
            [
                Rect::new(0.0, 0.0, 1280.0, 300.0),
                Rect::new(0.0, 400.0, 1280.0, 320.0),
                Rect::new(0.0, 300.0, 400.0, 100.0),
                Rect::new(600.0, 300.0, 680.0, 100.0),
            ]
        );
    }

    #[test]
    fn input_rect_follows_the_dialog_the_menu_the_drag_and_the_folder() {
        let f = fixture();
        let overlay = &f.overlay;
        assert!(!overlay.visible.get());
        assert_eq!(overlay.input_rect.get(), Rect::default(), "nothing shown");
        assert!(overlay.input_region.get().is_empty());
        // A folder: the work area with the panel.
        open_folder(&f);
        assert!(overlay.folder_here.get());
        assert!(overlay.visible.get());
        let area = overlay.profile.work_area.get();
        let panel = overlay.folder_panel.panel_rect.get();
        let left = area.x.min(panel.x);
        let top = area.y.min(panel.y);
        assert_eq!(
            overlay.input_rect.get(),
            Rect::new(
                left,
                top,
                (area.x + area.width).max(panel.x + panel.width) - left,
                (area.y + area.height).max(panel.y + panel.height) - top
            )
        );
        assert!(overlay.takes_keyboard.get());
        assert_eq!(overlay.keyboard.get(), KeyboardInteractivity::Exclusive);
        assert!(
            f.shell
                .shell_state
                .keyboard_holds
                .get()
                .get(SCREEN)
                .is_some_and(|holds| holds.iter().any(|key| key == KEYBOARD_HOLD)),
            "ShellState.holdKeyboard(screen, \"homeOverlay\", true)"
        );
        // All apps open on the screen: no keyboard.
        f.shell.shell_state.open_app_drawer(SCREEN);
        assert!(!overlay.takes_keyboard.get());
        f.shell.shell_state.close_all();
        // Feeding a drag: the whole window.
        overlay.feeding.set(true);
        assert_eq!(overlay.input_rect.get(), Rect::new(0.0, 0.0, 1280.0, 720.0));
        overlay.feeding.set(false);
        // The dialog: the whole window.
        f.shell.drag_controller.pending_uninstall.set(Some(
            crate::core::drag_controller::PendingUninstall {
                screen: SCREEN.to_owned(),
                item: DragItem {
                    app: "org.example.Notes".to_owned(),
                    ..DragItem::default()
                },
                info: hyper_shell_logic::core::uninstall::Classified::AppImage {
                    path: "/opt/apps/Notes.AppImage".into(),
                },
            },
        ));
        assert_eq!(overlay.input_rect.get(), Rect::new(0.0, 0.0, 1280.0, 720.0));
        f.shell.drag_controller.confirm_uninstall(false);
        f.shell.folder_state.close();
        assert!(!overlay.takes_keyboard.get());
        assert!(
            f.shell
                .shell_state
                .keyboard_holds
                .get()
                .get(SCREEN)
                .is_none_or(|holds| !holds.iter().any(|key| key == KEYBOARD_HOLD)),
            "released"
        );
    }

    #[test]
    fn a_close_request_for_its_screen_closes_the_item_menu() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let item = MenuItem {
            id,
            kind: "app".to_owned(),
            app: "org.example.Browser".to_owned(),
            ..MenuItem::default()
        };
        let source = MenuSource {
            container: "desktop".to_owned(),
            rect: Rect::new(10.0, 10.0, 48.0, 48.0),
            ..MenuSource::default()
        };
        f.overlay.open_menu(&item, &source);
        assert!(f.overlay.menu_here.get());
        f.shell.home_overlay_close.emit("ANOTHER-1".to_owned());
        assert!(f.overlay.menu_here.get(), "another screen's request");
        f.shell.home_overlay_close.emit(SCREEN.to_owned());
        assert!(!f.overlay.menu_here.get());
    }

    #[test]
    fn the_menu_of_a_desktop_item_has_the_qml_rows() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let item = MenuItem {
            id: id.clone(),
            kind: "app".to_owned(),
            app: "org.example.Browser".to_owned(),
            ..MenuItem::default()
        };
        let source = MenuSource {
            container: "desktop".to_owned(),
            rect: Rect::new(10.0, 10.0, 48.0, 48.0),
            from_keyboard: true,
            pre_drag: false,
            ..MenuSource::default()
        };
        f.overlay.open_menu(&item, &source);
        assert!(f.overlay.menu_here.get());
        assert_eq!(f.overlay.item_menu.title.get(), "Browser");
        let labels: Vec<_> = f
            .overlay
            .item_menu
            .actions
            .get()
            .iter()
            .map(|action| action.label.clone())
            .collect();
        assert_eq!(labels, ["Remove from desktop", "Keep in dock"]);
        assert!(f.overlay.menu_from_keyboard.get());
        assert!(
            f.overlay.takes_keyboard.get(),
            "a pointer's menu takes the keyboard"
        );
        // Keep in dock runs toggleDockApp.
        let actions = f.overlay.item_menu.actions.get();
        (actions[1].run.as_ref().unwrap())();
        assert!(f.shell.home_items.is_app_in_dock("org.example.Browser"));
        f.overlay.item_menu.close();
        assert!(!f.overlay.menu_from_keyboard.get() && !f.overlay.menu_from_drag.get());
        // In a folder: "Remove from folder"; a folder: Rename and Remove from desktop.
        f.overlay.open_menu(
            &item,
            &MenuSource {
                container: "folder".to_owned(),
                ..source.clone()
            },
        );
        let labels: Vec<_> = f
            .overlay
            .item_menu
            .actions
            .get()
            .iter()
            .map(|action| action.label.clone())
            .collect();
        assert_eq!(labels, ["Remove from folder", "Remove from dock"]);
        let a = f
            .shell
            .home_items
            .place_app("org.example.Terminal", &on_desktop(1, 0));
        let b = f
            .shell
            .home_items
            .place_app("org.example.Notes", &on_desktop(2, 0));
        let folder = f.shell.home_items.create_folder(&a, &b);
        f.shell.home_items.rename_folder(&folder, "");
        f.overlay.open_menu(
            &MenuItem {
                id: folder.clone(),
                kind: "folder".to_owned(),
                ..MenuItem::default()
            },
            &source,
        );
        let labels: Vec<_> = f
            .overlay
            .item_menu
            .actions
            .get()
            .iter()
            .map(|action| action.label.clone())
            .collect();
        assert_eq!(labels, ["Rename", "Remove from desktop"]);
        assert_eq!(f.overlay.item_menu.title.get(), "Unnamed folder");
        let icons: Vec<_> = f
            .overlay
            .item_menu
            .actions
            .get()
            .iter()
            .map(|action| action.icon.clone())
            .collect();
        assert_eq!(icons, ["edit", "close"]);
    }

    #[test]
    fn the_docks_request_opens_its_menu_here_with_its_windows() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &in_dock(0));
        let closed = Rc::new(Cell::new(0));
        let toplevel = {
            let closed = closed.clone();
            Toplevel::new_with_close(
                9,
                "org.example.Browser",
                "Browser",
                true,
                vec![SCREEN.into()],
                || {},
                move || closed.set(closed.get() + 1),
            )
        };
        let entry: DockEntry = hyper_shell_logic::dock::dock_model::Entry {
            key: format!("item:{id}"),
            id: id.clone(),
            kind: Kind::App,
            app_id: "org.example.Browser".to_owned(),
            name: "Browser".to_owned(),
            members: Vec::new(),
            pinned: true,
            windows: vec![WindowSnapshot {
                toplevel,
                app_id: "org.example.Browser".to_owned(),
                activated: true,
            }],
        };
        f.shell.shell_state.request_item_menu(
            SCREEN,
            MenuItem {
                id: id.clone(),
                kind: "app".to_owned(),
                app: "org.example.Browser".to_owned(),
                name: "Browser".to_owned(),
                items: Vec::new(),
            },
            MenuSource {
                container: "dock".to_owned(),
                host: "dock".to_owned(),
                output: SCREEN.to_owned(),
                rect: Rect::new(1220.0, 100.0, 48.0, 48.0),
                pre_drag: true,
                dock_entry: Some(entry),
                ..MenuSource::default()
            },
        );
        assert!(f.overlay.menu_here.get());
        let actions = f.overlay.item_menu.actions.get();
        let labels: Vec<_> = actions.iter().map(|action| action.label.clone()).collect();
        assert_eq!(labels, ["New window", "Remove from dock", "Close window"]);
        assert!(actions[0].launches);
        assert_eq!(
            f.overlay.item_menu.side.get(),
            if f.overlay.profile.dock_vertical.get() {
                MenuSide::Start
            } else {
                MenuSide::Auto
            }
        );
        (actions[2].run.as_ref().unwrap())();
        assert_eq!(closed.get(), 1, "Toplevel.close()");
        (actions[1].run.as_ref().unwrap())();
        assert!(
            f.shell.home_items.item(&id).is_none(),
            "the pinned item is removed"
        );
        // Another host's request is not the overlay's.
        f.overlay.item_menu.close();
        f.shell.shell_state.request_item_menu(
            SCREEN,
            MenuItem::default(),
            MenuSource {
                host: "shade".to_owned(),
                ..MenuSource::default()
            },
        );
        assert!(!f.overlay.menu_here.get());
    }

    #[test]
    fn a_long_press_on_a_desktop_item_opens_its_menu_and_the_drag_closes_it() {
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let rect = f.overlay.desktop_grid.icon_rect_of(&id);
        let drag = &f.shell.drag_controller;
        assert!(drag.begin(
            SCREEN,
            DragItem {
                id: id.clone(),
                kind: Kind::App,
                app: "org.example.Browser".to_owned(),
                ..DragItem::default()
            },
            hyper_shell_logic::core::drag_targets::Source {
                output: SCREEN.to_owned(),
                rect: Some(rect),
                ..hyper_shell_logic::core::drag_targets::Source::new(
                    Container::Desktop,
                    Container::Desktop
                )
            },
            rect.x + 24.0,
            rect.y + 24.0,
            -24.0,
            -24.0,
            rect.width,
            true,
            true
        ));
        assert!(f.overlay.menu_here.get(), "the pre-drag's popup");
        assert!(f.overlay.menu_from_drag.get());
        assert!(!f.overlay.menu_from_keyboard.get(), "a finger's");
        assert!(f.overlay.drag_here.get() && f.overlay.visible.get());
        assert_eq!(
            f.overlay.input_rect.get(),
            Rect::default(),
            "during a drag no input"
        );
        drag.move_to(rect.x + 24.0, rect.y + 60.0, 16.0);
        assert_eq!(drag.phase.get(), DragPhase::Dragging);
        assert!(!f.overlay.menu_here.get(), "dragStarted closes it");
        drag.cancel();
    }

    #[test]
    fn a_right_click_lifts_a_folder_app_with_its_menu_and_a_pointer_drag_without() {
        let f = fixture();
        let folder = open_folder(&f);
        let panel = &f.overlay.folder_panel;
        let first = panel.shown.get()[0].clone();
        let icon = panel.to_screen(panel.icon_rect_of(0));
        let (x, y) = (icon.x + icon.width / 2.0, icon.y + icon.height / 2.0);
        assert_eq!(panel.cell_at(x, y), first.id);
        // A right click: the drag with its popup, this window feeding it.
        f.overlay.pointer_press(x, y, 0.0, false, true);
        let drag = &f.shell.drag_controller;
        assert_eq!(drag.phase.get(), DragPhase::PreDrag);
        assert!(f.overlay.feeding.get());
        let source = drag.source.get().unwrap();
        assert_eq!(
            (source.container, source.host, source.folder_id.clone()),
            (Container::Folder, Container::Desktop, folder.clone())
        );
        assert_eq!(source.rect, Some(icon));
        assert!(f.overlay.menu_here.get());
        let labels: Vec<_> = f
            .overlay
            .item_menu
            .actions
            .get()
            .iter()
            .map(|action| action.label.clone())
            .collect();
        assert_eq!(labels[0], "Remove from folder");
        f.overlay.pointer_release(x, y, 10.0);
        assert!(!drag.active.get(), "released in place");
        assert!(!f.overlay.feeding.get(), "ended");
        f.overlay.item_menu.close();
        // A pointer pressed on the app and moved past dp(8): lifted without a popup, at once a drag.
        f.overlay.pointer_press(x, y, 100.0, false, false);
        f.overlay.pointer_move(x + 5.0, y, 116.0);
        assert!(!drag.active.get(), "within the slop");
        f.overlay.pointer_move(x + 9.0, y, 132.0);
        assert_eq!(drag.phase.get(), DragPhase::Dragging);
        assert!(f.overlay.feeding.get());
        assert!(!f.overlay.menu_here.get());
        assert_eq!(drag.x.get(), x + 9.0, "the move after the lift");
        f.overlay.pointer_cancel();
        assert_eq!(drag.phase.get(), DragPhase::Dropping);
        assert!(run_until(ms(2000), || !drag.active.get()));
        // A right click outside the panel closes the folder.
        f.overlay.pointer_press(5.0, 700.0, 0.0, false, true);
        assert!(!f.shell.folder_state.is_open.get());
    }

    #[test]
    fn keys_go_to_the_dialog_then_the_menu_then_the_folder() {
        let f = fixture();
        open_folder(&f);
        // The folder takes Escape (it closes).
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let item = MenuItem {
            id,
            kind: "app".to_owned(),
            app: "org.example.Browser".to_owned(),
            ..MenuItem::default()
        };
        f.overlay.open_menu(
            &item,
            &MenuSource {
                container: "desktop".to_owned(),
                from_keyboard: true,
                ..MenuSource::default()
            },
        );
        assert!(key(&f, Keysym::ESCAPE));
        assert!(!f.overlay.menu_here.get(), "the menu first");
        assert!(f.shell.folder_state.is_open.get());
        f.shell.drag_controller.pending_uninstall.set(Some(
            crate::core::drag_controller::PendingUninstall {
                screen: SCREEN.to_owned(),
                item: DragItem {
                    app: "org.example.Notes".to_owned(),
                    ..DragItem::default()
                },
                info: hyper_shell_logic::core::uninstall::Classified::AppImage {
                    path: "/opt/apps/Notes.AppImage".into(),
                },
            },
        ));
        assert!(key(&f, Keysym::ESCAPE));
        assert!(
            f.shell.drag_controller.pending_uninstall.get().is_none(),
            "the dialog first"
        );
        assert!(f.shell.folder_state.is_open.get());
        assert!(key(&f, Keysym::ESCAPE));
        assert!(!f.shell.folder_state.is_open.get(), "then the folder");
        assert!(!key(&f, Keysym::ESCAPE), "nothing left to take it");
    }

    #[test]
    fn a_key_release_is_not_another_press() {
        // Keys.onPressed: one keystroke (a press and its release) moves the menu's row once.
        let f = fixture();
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(0, 0));
        let item = MenuItem {
            id,
            kind: "app".to_owned(),
            app: "org.example.Browser".to_owned(),
            ..MenuItem::default()
        };
        f.overlay.open_menu(
            &item,
            &MenuSource {
                container: "desktop".to_owned(),
                from_keyboard: true,
                ..MenuSource::default()
            },
        );
        assert!(f.overlay.menu_here.get());
        let menu = &f.overlay.item_menu;
        let start = menu.current_row.get();
        let expected = menu.next_runnable(start, 1);
        assert_ne!(
            expected,
            menu.next_runnable(expected, 1),
            "two rows to move between"
        );
        assert!(key(&f, Keysym::DOWN));
        assert_eq!(menu.current_row.get(), expected);
        let mut release = played_key(f.window.surface().clone(), Keysym::DOWN, ms(0));
        release.state = KeyState::Released;
        assert!(!f.overlay.handle_key(&release), "a release is nobody's");
        assert_eq!(menu.current_row.get(), expected);
        assert!(f.overlay.menu_here.get());
    }

    #[test]
    fn the_desktop_zones_are_published() {
        let f = fixture();
        let zones = f.shell.drag_controller.zones.get();
        let grid = zones[SCREEN].desktop_grid.clone().expect("always");
        assert_eq!(grid.layout, f.overlay.desktop_grid.layout.get());
        assert!(
            zones[SCREEN].desktop.is_none(),
            "while the desktop does not show"
        );
        let id = f
            .shell
            .home_items
            .place_app("org.example.Browser", &on_desktop(1, 0));
        let zones = f.shell.drag_controller.zones.get();
        assert_eq!(
            zones[SCREEN].desktop_grid.clone().unwrap().placements,
            f.overlay.desktop_grid.placements.get()
        );
        // A drag from the desktop with all apps closed shows the desktop: the zone `desktop`.
        let rect = f.overlay.desktop_grid.icon_rect_of(&id);
        assert!(f.shell.drag_controller.begin(
            SCREEN,
            DragItem {
                id,
                kind: Kind::App,
                app: "org.example.Browser".to_owned(),
                ..DragItem::default()
            },
            hyper_shell_logic::core::drag_targets::Source {
                output: SCREEN.to_owned(),
                rect: Some(rect),
                ..hyper_shell_logic::core::drag_targets::Source::new(
                    Container::Desktop,
                    Container::Desktop
                )
            },
            rect.x,
            rect.y,
            0.0,
            0.0,
            rect.width,
            false,
            false
        ));
        assert!(f.overlay.desktop_shown.get());
        let desktop = f.shell.drag_controller.zones.get()[SCREEN]
            .desktop
            .clone()
            .expect("shown");
        assert_eq!(desktop.layout, Some(f.overlay.desktop_grid.layout.get()));
        assert_eq!(
            desktop.icon_size,
            f.overlay.desktop_grid.layout.get().icon_size
        );
        // The spring layer fades in over LIFT_MS and loads the wallpaper.
        f.window.frames(ms(2000), ms(2300), ms(16));
        assert_eq!(f.overlay.spring_layer.opacity.get(), 1.0);
        assert!(f.overlay.used.get());
        f.shell.drag_controller.cancel();
    }

    #[test]
    fn a_launched_folder_app_closes_the_folder() {
        let f = fixture();
        open_folder(&f);
        let first = f.overlay.folder_panel.shown.get()[0].clone();
        f.overlay.launch_item(&first.id);
        assert!(!f.shell.folder_state.is_open.get());
    }

    #[test]
    fn toasts_name_the_failure() {
        let f = fixture();
        f.overlay
            .show_toast(FailureMessage::NeedsAuthorization, "Files");
        assert_eq!(
            f.overlay.toast.text.get(),
            "Uninstalling Files needs authorization"
        );
        f.overlay.show_toast(FailureMessage::NotOwned, "Notes");
        assert_eq!(f.overlay.toast.text.get(), "Notes is not yours to delete");
        f.overlay.show_toast(FailureMessage::Failed, "Notes");
        assert_eq!(f.overlay.toast.text.get(), "Notes could not be uninstalled");
        assert!(f.overlay.visible.get(), "the toast maps the window");
    }

    #[test]
    fn a_mouse_through_the_window_presses_the_folder() {
        let f = fixture();
        open_folder(&f);
        let panel = &f.overlay.folder_panel;
        let icon = panel.to_screen(panel.icon_rect_of(0));
        let at = hypertk::core::geom::Point::new((icon.x + 10.0) as f32, (icon.y + 10.0) as f32);
        f.window
            .mouse(MotionAction::Down, Button::Secondary, at, ms(5000));
        assert_eq!(
            f.shell.drag_controller.phase.get(),
            DragPhase::PreDrag,
            "a right click lifts"
        );
        assert!(
            f.shell
                .services
                .hyperwm
                .dispatched()
                .iter()
                .any(|line| line == CANCEL_LONG_PRESS_DISPATCH)
        );
        f.window
            .mouse(MotionAction::Up, Button::Secondary, at, ms(5050));
        assert!(!f.shell.drag_controller.active.get());
    }
}
