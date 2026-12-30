// Ported from hyper-shell (Apache-2.0):
//   Modules/Wallpaper/Wallpaper.qml
// See LICENSES/Apache-2.0.txt.
//
// The desktop is Launcher3's home screen (AOSP android17-qpr2-release: Workspace, CheckLongPressHelper,
// StatusBarTouchController) as the QML file describes it.
//
// PORT: one `WallpaperWindow` per screen over `hypertk::per_screen`; the desktop's icons are a `DesktopGrid`
// (Modules/Home/DesktopGrid.qml) and their drags the drag controller's (Core/DragController.qml); the `MouseArea` is
// an exclusive `PointHandler` for the left and right buttons: its own point tells the device (touch screen or stylus:
// a finger or a pen), which is what the passive `touchWatch` answered. The window's content (everything inside the `PanelWindow`) is a private
// `WallpaperContent` on the window's content item, so that it also lives in a headless window for the tests; the
// window binds its keyboard focus and colour to the content's. A screen whose window cannot be made is logged
// (`{screen}: {error}`) and the other screens go on. The `Loader` of the wallpaper keeps the `WallpaperView` with its
// item (disposed with it). The QML face's growth with the raise progress is not ported: the desktop is never raised
// over the windows (below), so the face is only the holder of the image and the video.
// P5: the video wallpaper's view (docs/SHELL-P5.md section 8) sits in the face over the image.
//
// P7 (docs/SHELL-P7.md section 7.4): embedded in HyperWM the wallpaper is two layer windows per output on the Desktop
// layer: the first, role `Wallpaper`, draws the still image or shows the video's frames as one external image (HyperWM
// draws it in the overview's desk tiles and keeps no other Desktop element there), the second, plain, above it, holds the
// desktop's icons and its input. The desktop is never raised over the windows (HyperWM's home hides the windows over it;
// over a fullscreen window only the frame comes up, `FrameWindow`), so the QML's raised overlay layout (one window
// holding the face, the icons and the input, in the overlay layer) is not ported.
//
// Owner: shell-wallpaper-dock; next-frame-dock in fleet 3 (docs/NEXT-PORT.md).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::drag_motion;
use hyper_shell_logic::core::drag_targets::Source;
use hyper_shell_logic::core::drawer::{self, Axis, Swipe};
use hyper_shell_logic::core::home_items::{Container, Kind};
use hyper_shell_logic::core::profile::Edge;
use hyper_shell_logic::wallpaper::shade_pull::{self, PullEnd, ShadePull};
use hypertk::core::geom::{Color, Size};
use hypertk::embedded::contract::scene::ElementRole;
use hypertk::handlers::PointEvent;
use hypertk::input::{Button, Buttons, DeviceClass, DeviceSet};
use hypertk::{
    Anchors, Component, Dispose, Instantiator, Item, KeyboardInteractivity, Layer, LayerWindow,
    LayerWindowOptions, Loader, Memo, PointHandler, Prop, Screen, Timer,
};

use crate::context::{Shell, ShellContext};
use crate::core::drag_controller::{DragController, DragItem};
use crate::core::folder_state::FolderHost;
use crate::core::now_ms;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::shell_state::{DrawerState, PlayedPointer, PointerPhase, ShellState};
use crate::home::desktop_grid::{DesktopGrid, DesktopItem, GridMode};
use crate::services::hyperwm::CANCEL_LONG_PRESS_DISPATCH;
use crate::shell::Module;
use crate::wallpaper::video::VideoWallpaperView;
use crate::wallpaper::video::playback::Role;
use crate::widgets::folder_icon::PreviewItem;
use crate::widgets::press_tracker::PressTracker;
use crate::widgets::wallpaper_view::WallpaperView;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The namespace of the windows.
pub const NAMESPACE: &str = "hyper-shell:wallpaper";
/// The namespace of the desktop's window (icons and input) above the wallpaper's when embedded.
pub const DESKTOP_NAMESPACE: &str = "hyper-shell:desktop";
/// How long the desktop takes the keyboard exclusively when it goes home, ms (`keyboardTimer`).
const KEYBOARD_MS: u64 = 600;
/// How long after a finger's touch there is no hover, ms (`touchCooldown`).
const TOUCH_COOLDOWN_MS: u64 = 1000;

/// The wallpaper module: a window on every screen, created as screens appear and closed as they go.
pub struct Wallpaper {
    windows: RefCell<Option<Instantiator<ScreenWindow, Screen>>>,
}

/// A screen's window, or none when it could not be made (the instantiator's object).
#[derive(Clone)]
struct ScreenWindow(Option<Rc<WallpaperWindow>>);

impl PartialEq for ScreenWindow {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Dispose for ScreenWindow {
    fn dispose(&self) {
        if let Some(window) = &self.0 {
            window.close();
        }
    }
}

impl Wallpaper {
    /// The module (the shell's module list calls it for "Wallpaper").
    pub fn new(shell: &Shell) -> Result<Rc<Wallpaper>, hypertk::Error> {
        let creator = shell.clone();
        let windows = hypertk::per_screen(shell.app(), move |screen| {
            match WallpaperWindow::new(&creator, screen) {
                Ok(window) => ScreenWindow(Some(window)),
                Err(error) => {
                    log::warn!("{}: {error}", screen.name());
                    ScreenWindow(None)
                }
            }
        });
        Ok(Rc::new(Wallpaper {
            windows: RefCell::new(Some(windows)),
        }))
    }

    /// The windows, in the screens' order.
    #[allow(dead_code)] // Contract member that later phases read.
    pub fn windows(&self) -> Vec<Rc<WallpaperWindow>> {
        self.windows
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |windows| {
                windows
                    .objects()
                    .into_iter()
                    .filter_map(|window| window.0)
                    .collect()
            })
    }
}

impl Module for Wallpaper {
    fn close(&self) {
        // Dropping the instantiator disposes (closes) every window.
        let windows = self.windows.borrow_mut().take();
        drop(windows);
    }
}

/// The wallpaper behind the windows on one screen: two windows on HyperWM's Desktop scene layer (all anchors; exclusive
/// zone -1). The first (namespace `hyper-shell:wallpaper`, role `Wallpaper`; colour `Theme.surface` while it draws the
/// wallpaper, else transparent) shows the settings' image, the default wallpaper or the video; the second
/// (`hyper-shell:desktop`, plain, above it) holds the desktop's icons and the drags on the desktop (away from the dock's
/// edge: all apps; down: the shade), and takes the keyboard at home (exclusive for a moment, on demand after). Home
/// leaves both where they are: HyperWM's home hides the windows over them. The desktop is never raised over the windows:
/// over a fullscreen window the frame alone comes up with all apps or the shade (`FrameWindow`, `LayerProps::raised`).
#[allow(dead_code)] // Contract members that later phases read (P3's dev player feeds the pointer functions).
pub struct WallpaperWindow {
    pub window: LayerWindow,
    /// The desktop's window (its icons and input) above `window`, which draws the wallpaper only.
    pub desktop_window: LayerWindow,
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `takingKeyboard`.
    pub taking_keyboard: Prop<bool>,
    /// `home`: `ShellState.isHome(screen)`.
    pub home: Memo<bool>,
    content: Rc<WallpaperContent>,
}

#[allow(dead_code)] // Contract members that later phases read (P3's dev player feeds the pointer functions).
impl WallpaperWindow {
    /// The window of a screen.
    pub fn new(
        shell: &Shell,
        screen: &hypertk::Screen,
    ) -> Result<Rc<WallpaperWindow>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        let screen_name = profile.screen.name.clone();
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Background,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name.clone()),
                role: ElementRole::Wallpaper,
                ..LayerWindowOptions::default()
            },
        )?;
        // The desktop's icons and input in a plain window above the wallpaper's (created after it: above it).
        let desktop_window = {
            let made = LayerWindow::new(
                shell.app(),
                LayerWindowOptions {
                    layer: Layer::Background,
                    anchors: Anchors::ALL,
                    size: Size::new(0.0, 0.0),
                    exclusive_zone: -1,
                    keyboard: KeyboardInteractivity::None,
                    namespace: DESKTOP_NAMESPACE.to_owned(),
                    output: Some(screen_name.clone()),
                    ..LayerWindowOptions::default()
                },
            );
            match made {
                Ok(desktop) => {
                    desktop.color().set(Color::TRANSPARENT);
                    desktop
                }
                Err(error) => {
                    window.close();
                    return Err(error);
                }
            }
        };
        let desktop_root = desktop_window.content_item();
        let content = WallpaperContent::new(
            shell,
            profile.clone(),
            &window.content_item(),
            &desktop_root,
        );
        let keyboard = content.keyboard.clone();
        // The window that holds the desktop's input takes the keyboard.
        desktop_window.props().keyboard.bind(move || keyboard.get());
        let color = content.color.clone();
        window.color().bind(move || color.get());
        // The video's frames go to this window (`video::embedded`).
        crate::wallpaper::video::embedded::register_window(Role::Wallpaper, &screen_name, &window);
        Ok(Rc::new(WallpaperWindow {
            window,
            desktop_window,
            profile,
            screen_name,
            taking_keyboard: content.taking_keyboard.clone(),
            home: content.home.clone(),
            content,
        }))
    }

    /// `mayPull()`.
    pub fn may_pull(&self) -> bool {
        self.content.may_pull()
    }

    /// `mayPressItems()`.
    pub fn may_press_items(&self) -> bool {
        self.content.may_press_items()
    }

    /// `pointerPress(x, y, t, touch, button)`: `right_button` for the right button.
    pub fn pointer_press(&self, x: f64, y: f64, t: f64, touch: bool, right_button: bool) {
        self.content.pointer_press(x, y, t, touch, right_button);
    }

    /// `pointerMove(x, y, t)`.
    pub fn pointer_move(&self, x: f64, y: f64, t: f64) {
        self.content.pointer_move(x, y, t);
    }

    /// `pointerRelease(x, y, t)`.
    pub fn pointer_release(&self, x: f64, y: f64, t: f64) {
        self.content.pointer_release(x, y, t);
    }

    /// `pointerCancel()`.
    pub fn pointer_cancel(&self) {
        self.content.pointer_cancel();
    }

    pub fn close(&self) {
        self.desktop_window.close();
        crate::wallpaper::video::embedded::unregister_window(Role::Wallpaper, &self.screen_name);
        self.window.close();
    }
}

/// What the QML's `PanelWindow` holds: the desktop's state, its face and its input, on a window's content item.
#[allow(dead_code)] // The elements and the handler are kept with the content.
struct WallpaperContent {
    this: Weak<WallpaperContent>,
    shell: Weak<ShellContext>,
    shell_state: Rc<ShellState>,
    drag_controller: Rc<DragController>,
    profile: Rc<ScreenProfile>,
    screen_name: String,
    /// `swipe`: `Drawer.createSwipe(metrics.edge === "bottom" ? "y" : "x", TOUCH_SLOP_DP * metrics.pxPerDp)`, a
    /// binding: a new one whenever the frame's metrics change.
    swipe: RefCell<Swipe>,
    swipe_params: Memo<(Axis, f64)>,
    /// `pull`: `ShadePull.create(SLOP_DP * metrics.pxPerDp)`, likewise.
    pull: RefCell<ShadePull>,
    pull_slop: Memo<f64>,
    /// `pressedItem`: the desktop item under the press.
    pressed_item: RefCell<Option<DesktopItem>>,
    /// `pressedItem?.id ?? ""` for the grid.
    pressed_id: Prop<String>,
    /// `pressTouch`.
    press_touch: Cell<bool>,
    /// `pressButton === Qt.RightButton`.
    press_right: Cell<bool>,
    /// `touchRecently`: a finger touched lately: no hover (HyperWM leaves its cursor where the finger was).
    touch_recently: Prop<bool>,
    /// `feeding`: an icon of this desktop is lifted (this window feeds the drag).
    feeding: Memo<bool>,
    taking_keyboard: Prop<bool>,
    /// `overlayHasKeyboard`.
    overlay_has_keyboard: Memo<bool>,
    home: Memo<bool>,
    /// Home with the windows gone (`ShellState::home_entered`).
    home_entered: Memo<bool>,
    /// `WlrLayershell.keyboardFocus`.
    keyboard: Memo<KeyboardInteractivity>,
    /// `color`.
    color: Memo<Color>,
    /// The holder of the wallpaper's image and video.
    face: Item,
    loader: Loader,
    /// The video wallpaper's view, over the image and under the icons (docs/SHELL-P5.md, R5).
    video: Rc<VideoWallpaperView>,
    grid: Rc<DesktopGrid>,
    tracker: Rc<PressTracker>,
    touch_cooldown: Timer,
    keyboard_timer: Timer,
    /// The `MouseArea`: input reaches the wallpaper only where no window is.
    input: Item,
    pointer: PointHandler,
}

impl WallpaperContent {
    fn new(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        root: &Item,
        desktop_root: &Item,
    ) -> Rc<WallpaperContent> {
        let content = Rc::new_cyclic(|this| {
            WallpaperContent::build(shell, profile, root, desktop_root, this.clone())
        });
        content.connect();
        content
    }

    fn build(
        shell: &Shell,
        profile: Rc<ScreenProfile>,
        root: &Item,
        desktop_root: &Item,
        this: Weak<WallpaperContent>,
    ) -> Self {
        // The desktop is a window of its own over the wallpaper's (`desktop_root`), and is never raised over the windows.
        let shell_state = shell.shell_state.clone();
        let drag_controller = shell.drag_controller.clone();
        let settings = shell.settings.clone();
        let theme = shell.theme.clone();
        let screen_name = profile.screen.name.clone();

        // The way all apps comes in on this screen, from the frame: along x with the dock on the right.
        let metrics = cloned!(shell_state, screen_name => Memo::new(move || shell_state.drawer_metrics_of(&screen_name)));
        let swipe_params = cloned!(metrics => Memo::new(move || {
            let metrics = metrics.get();
            (
                if metrics.edge == Edge::Bottom { Axis::Y } else { Axis::X },
                drawer::TOUCH_SLOP_DP * metrics.px_per_dp,
            )
        }));
        let pull_slop =
            cloned!(metrics => Memo::new(move || shade_pull::SLOP_DP * metrics.get().px_per_dp));
        let (axis, slop) = swipe_params.get_untracked();
        let swipe = RefCell::new(drawer::create_swipe(axis, slop));
        let pull = RefCell::new(shade_pull::create(pull_slop.get_untracked()));

        let feeding = cloned!(drag_controller, screen_name => Memo::new(move || {
            drag_controller.active.get()
                && drag_controller.screen.with(|on| *on == screen_name)
                && drag_controller.source.with(|source| {
                    source
                        .as_ref()
                        .is_some_and(|source| source.container == Container::Desktop && source.host == Container::Desktop)
                })
        }));
        // Going home, the desktop takes the keyboard from the windows that went under it: exclusively for a moment, then
        // on demand, which keeps it until a window takes it back. Under an overlay that holds the keyboard it stays
        // exclusive, and a moment longer once the overlay has let go.
        let taking_keyboard = Prop::new(false);
        let overlay_has_keyboard = cloned!(shell_state, screen_name => Memo::new(move || shell_state.overlay_has_keyboard(&screen_name)));
        let home = cloned!(shell_state, screen_name => Memo::new(move || shell_state.is_home(&screen_name)));
        // Home with the windows gone (HyperWM moved them): only then the desktop takes the keyboard exclusively.
        let home_entered = cloned!(shell_state, screen_name => Memo::new(move || shell_state.home_entered(&screen_name)));

        // The video wallpaper's view (P5): while it covers this screen, the image is not needed.
        let video = shell.video_wallpaper().view(shell, &screen_name);
        let covering = video.covering.clone();
        let color = cloned!(settings, theme, covering => Memo::new(move || {
            // The video wallpaper's view draws its own black.
            if covering.get() {
                Color::TRANSPARENT
            } else if settings.draw_wallpaper.get() {
                theme.surface.get()
            } else {
                Color::TRANSPARENT
            }
        }));
        let keyboard = cloned!(home, taking_keyboard, overlay_has_keyboard => Memo::new(move || {
            if home.get() {
                if taking_keyboard.get() || overlay_has_keyboard.get() {
                    KeyboardInteractivity::Exclusive
                } else {
                    KeyboardInteractivity::OnDemand
                }
            } else {
                KeyboardInteractivity::None
            }
        }));

        // CheckLongPressHelper with View's tap timeout, for the icon under the press.
        let tracker = PressTracker::new();
        tracker
            .slop
            .bind(cloned!(profile => move || profile.dp(drag_motion::TOUCH_SLOP_DP)));
        let touch_recently = Prop::new(false);
        let touch_cooldown = Timer::with_interval(Duration::from_millis(TOUCH_COOLDOWN_MS));

        // The holder of the wallpaper's image and video.
        let face = Item::new();
        face.set_debug_name("Wallpaper.face");
        root.add_child(&face);
        face.anchors().fill(Some(root));

        let weak_shell = Rc::downgrade(shell);
        let loader = Loader::with_component(Component::new(move || {
            let Some(shell) = weak_shell.upgrade() else {
                return Item::new();
            };
            let view = WallpaperView::new(&shell);
            let item = view.item.clone();
            item.scope().on_drop(move || drop(view));
            item
        }));
        face.add_child(&loader);
        loader.anchors().fill(Some(&face));
        face.add_child(&video.item);
        video.item.anchors().fill(Some(&face));
        loader.active.bind(cloned!(settings, covering => move || {
            settings.draw_wallpaper.get() && !covering.get()
        }));

        // The desktop's icons; they take no input themselves.
        let pressed_id = Prop::new(String::new());
        let grid = DesktopGrid::new(shell, profile.clone());
        // In the desktop's own window, over the wallpaper's.
        desktop_root.add_child(&grid.item);
        grid.item.anchors().fill(Some(desktop_root));
        grid.mode.set(GridMode::Static);
        grid.pressed_item
            .bind(cloned!(pressed_id => move || pressed_id.get()));
        let (press_shown, beyond_slop) = (tracker.press_shown.clone(), tracker.beyond_slop.clone());
        grid.press_shown
            .bind(move || press_shown.get() && !beyond_slop.get());
        grid.hover_enabled
            .bind(cloned!(profile, touch_recently => move || !profile.touch_first.get() && !touch_recently.get()));

        let keyboard_timer = Timer::with_interval(Duration::from_millis(KEYBOARD_MS));

        // Input reaches the wallpaper only where no window is: the desktop's window, over the icons, so that it hears
        // every press first.
        let input = Item::new();
        input.set_debug_name("Wallpaper.input");
        desktop_root.add_child(&input);
        input.anchors().fill(Some(desktop_root));
        let pointer = PointHandler::new(&input);
        pointer.exclusive.set(true);
        pointer.accepted_devices.set(DeviceSet::ALL);
        pointer.accepted_buttons.set(
            Buttons::default()
                .with(Button::Primary)
                .with(Button::Secondary),
        );

        WallpaperContent {
            this,
            shell: Rc::downgrade(shell),
            shell_state,
            drag_controller,
            profile,
            screen_name,
            swipe,
            swipe_params,
            pull,
            pull_slop,
            pressed_item: RefCell::new(None),
            pressed_id,
            press_touch: Cell::new(false),
            press_right: Cell::new(false),
            touch_recently,
            feeding,
            taking_keyboard,
            overlay_has_keyboard,
            home,
            home_entered,
            keyboard,
            color,
            face,
            loader,
            video,
            grid,
            tracker,
            touch_cooldown,
            keyboard_timer,
            input,
            pointer,
        }
    }

    /// The handlers that need the finished content, held in the face's scope.
    fn connect(self: &Rc<Self>) {
        let scope = self.face.scope();
        let this = self.this.clone();
        scope.add(
            cloned!(this => self.swipe_params.on_change(move |&(axis, slop)| {
                if let Some(content) = this.upgrade() {
                    *content.swipe.borrow_mut() = drawer::create_swipe(axis, slop);
                }
            })),
        );
        scope.add(cloned!(this => self.pull_slop.on_change(move |&slop| {
            if let Some(content) = this.upgrade() {
                *content.pull.borrow_mut() = shade_pull::create(slop);
            }
        })));
        // onHomeChanged: once the windows have gone under it, the desktop takes the keyboard; leaving home, it lets the
        // keyboard go at once (HyperWM gives no window the focus while a surface holds it exclusively).
        scope.add(
            cloned!(this => self.home_entered.on_change(move |&entered| {
                if let Some(content) = this.upgrade()
                    && entered
                {
                    content.take_keyboard();
                }
            })),
        );
        scope.add(cloned!(this => self.home.on_change(move |&home| {
            if let Some(content) = this.upgrade()
                && !home
            {
                content.taking_keyboard.set(false);
            }
        })));
        scope.add(
            cloned!(this => self.overlay_has_keyboard.on_change(move |&holds| {
                if let Some(content) = this.upgrade()
                    && !holds
                    && content.home_entered.get_untracked()
                {
                    content.take_keyboard();
                }
            })),
        );
        scope.add(
            cloned!(this => self.keyboard_timer.triggered.connect(move |()| {
                if let Some(content) = this.upgrade() {
                    content.taking_keyboard.set(false);
                }
            })),
        );
        scope.add(
            cloned!(this => self.touch_cooldown.triggered.connect(move |()| {
                if let Some(content) = this.upgrade() {
                    content.touch_recently.set(false);
                }
            })),
        );
        scope.add(cloned!(this => self.tracker.tap.connect(move |_| {
            if let Some(content) = this.upgrade() {
                content.tap_item();
            }
        })));
        scope.add(
            cloned!(this => self.tracker.long_press.connect(move |&(x, y)| {
                if let Some(content) = this.upgrade() {
                    content.begin_item_drag(x, y, true, true);
                }
            })),
        );

        // The MouseArea's press, move, release and cancel.
        scope.add(cloned!(this => self.pointer.pressed.connect(move |point: &PointEvent| {
            let Some(content) = this.upgrade() else {
                return;
            };
            // HyperWM turns a finger resting half a second into a right click, cancelling the touch first: a slow
            // drag, or a long press on an icon and the drag after it, would end there. Its `cancellongpress`
            // dispatcher keeps the touch (with a mouse there is no long press, and nothing happens).
            if let Some(shell) = content.shell.upgrade() {
                shell.services.hyperwm.dispatch(CANCEL_LONG_PRESS_DISPATCH);
            }
            let touch = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus);
            let right = point.buttons.contains(Button::Secondary) && !point.buttons.contains(Button::Primary);
            let at = point.window_position;
            content.pointer_press(f64::from(at.x), f64::from(at.y), now_ms(), touch, right);
        })));
        scope.add(
            cloned!(this => self.pointer.moved.connect(move |point: &PointEvent| {
                if let Some(content) = this.upgrade() {
                    let at = point.window_position;
                    content.pointer_move(f64::from(at.x), f64::from(at.y), now_ms());
                }
            })),
        );
        scope.add(
            cloned!(this => self.pointer.released.connect(move |point: &PointEvent| {
                if let Some(content) = this.upgrade() {
                    let at = point.window_position;
                    content.pointer_release(f64::from(at.x), f64::from(at.y), now_ms());
                }
            })),
        );
        scope.add(cloned!(this => self.pointer.canceled.connect(move |()| {
            if let Some(content) = this.upgrade() {
                content.pointer_cancel();
            }
        })));

        // A finger played on the desktop by IPC (HYPER_SHELL_DEV=1, ShellState.drawerPointerPlayed), as if no window
        // were there.
        scope.add(
            cloned!(this => self.shell_state.drawer_pointer_played.connect(move |played| {
                if let Some(content) = this.upgrade() {
                    content.played(played);
                }
            })),
        );
    }

    /// `takingKeyboard = true; keyboardTimer.restart()`.
    fn take_keyboard(&self) {
        self.taking_keyboard.set(true);
        self.keyboard_timer.restart();
    }

    /// `onDrawerPointerPlayed(screen, surface, phase, x, y)`.
    fn played(&self, played: &PlayedPointer) {
        if played.screen != self.screen_name || played.surface != "desktop" {
            return;
        }
        match played.phase {
            PointerPhase::Press => self.pointer_press(played.x, played.y, now_ms(), true, false),
            PointerPhase::Move => self.pointer_move(played.x, played.y, now_ms()),
            PointerPhase::Cancel => self.pointer_cancel(),
            PointerPhase::Release => self.pointer_release(played.x, played.y, now_ms()),
        }
    }

    /// `mayPull()`: a drag down here may pull the shade on the plain desktop only: all apps closed, the shade not open
    /// or dragged anywhere (Launcher3 pulls it in the normal state only), the session not locked.
    fn may_pull(&self) -> bool {
        let state = &self.shell_state;
        let dragged_nowhere = self
            .shell
            .upgrade()
            .is_none_or(|shell| shell.shade_control.drag_screen.get_untracked().is_empty());
        !state.locked.get_untracked()
            && state.drawer_state(&self.screen_name) == DrawerState::Closed
            && state.shade_screen.get_untracked() != self.screen_name
            && dragged_nowhere
    }

    /// `mayPressItems()`: the icons take presses on the plain desktop as well: nothing else open on this screen.
    fn may_press_items(&self) -> bool {
        let state = &self.shell_state;
        self.may_pull()
            && state.recents_screen.get_untracked() != self.screen_name
            && state.power_menu_screen.get_untracked() != self.screen_name
            && !self.drag_controller.active.get_untracked()
    }

    /// `beginItemDrag(x, y, touch, withPopup)`: lifts the pressed icon: a finger's long press or a right click
    /// (with the popup), or a pointer's drag past the slop (from the press's place). The desktop's swipe and pull of
    /// the shade stop: the drag has the finger.
    fn begin_item_drag(&self, x: f64, y: f64, touch: bool, with_popup: bool) -> bool {
        let Some(item) = self.pressed_item.borrow().clone() else {
            return false;
        };
        let rect = self.grid.icon_rect_of(&item.id);
        let dragged = DragItem {
            id: item.id.clone(),
            kind: if item.kind == "folder" {
                Kind::Folder
            } else {
                Kind::App
            },
            app: item.app.clone(),
            name: item.name.clone(),
            // `(item.folderItems ?? []).map(member => member.id)`: the desktop passes its folder's apps by id only.
            items: item
                .folder_items
                .iter()
                .map(|member| PreviewItem {
                    id: member.id.clone(),
                    ..Default::default()
                })
                .collect(),
        };
        let source = Source {
            output: self.screen_name.clone(),
            col: Some(item.col),
            row: Some(item.row),
            rect: Some(rect),
            ..Source::new(Container::Desktop, Container::Desktop)
        };
        let ok = self.drag_controller.begin(
            &self.screen_name,
            dragged,
            source,
            x,
            y,
            rect.x - x,
            rect.y - y,
            rect.width,
            touch,
            with_popup,
        );
        if !ok {
            return false;
        }
        drawer::swipe_cancel(&mut self.swipe.borrow_mut());
        shade_pull::cancel(&mut self.pull.borrow_mut());
        self.tracker.cancel();
        true
    }

    /// `tapItem()`: a tap on an icon starts its app or opens its folder.
    fn tap_item(&self) {
        let Some(item) = self.pressed_item.borrow().clone() else {
            return;
        };
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        if item.kind == "folder" {
            shell.folder_state.open(
                &self.screen_name,
                &item.id,
                FolderHost::Desktop,
                self.grid.icon_rect_of(&item.id),
            );
            return;
        }
        let Some(entry) = shell.home_items.entry_of(&item.app) else {
            return;
        };
        shell.home_items.launch(&entry, None, &self.screen_name);
        self.shell_state.close_all();
    }

    /// `pointerPress(x, y, t, touch, button)`: the finger's way on the screen, x and y in its logical pixels, t in ms.
    /// A long press on an icon lifts it; otherwise whichever starts first, a drag of all apps or a pull of the shade,
    /// takes the finger to its release.
    fn pointer_press(&self, x: f64, y: f64, t: f64, touch: bool, right_button: bool) {
        if self.feeding.get_untracked() {
            return;
        }
        self.press_touch.set(touch);
        self.press_right.set(right_button);
        if touch {
            self.touch_recently.set(true);
            self.touch_cooldown.restart();
            self.grid.touched();
        }
        let pressed = if self.may_press_items() {
            self.grid.item_at(x, y)
        } else {
            None
        };
        self.pressed_id.set(
            pressed
                .as_ref()
                .map(|item| item.id.clone())
                .unwrap_or_default(),
        );
        let has_item = pressed.is_some();
        *self.pressed_item.borrow_mut() = pressed;
        if has_item {
            self.tracker.press(x, y, t, touch);
        } else {
            self.tracker.cancel();
        }
        if right_button {
            if has_item {
                self.begin_item_drag(x, y, false, true);
            }
            return;
        }
        // Swipes are a finger's or a pen's: a mouse drags icons and clicks, it does not swipe all apps in or the shade
        // down.
        if !touch {
            drawer::swipe_cancel(&mut self.swipe.borrow_mut());
            shade_pull::cancel(&mut self.pull.borrow_mut());
            return;
        }
        drawer::swipe_press(&mut self.swipe.borrow_mut(), x, y, t);
        let allowed = self.may_pull();
        shade_pull::press(&mut self.pull.borrow_mut(), x, y, t, allowed);
    }

    /// `pointerMove(x, y, t)`.
    fn pointer_move(&self, x: f64, y: f64, t: f64) {
        if self.feeding.get_untracked() {
            self.drag_controller.move_to(x, y, t);
            return;
        }
        if self.press_right.get() {
            return;
        }
        if self.pressed_item.borrow().is_some() && self.tracker.pressed.get_untracked() {
            self.tracker.move_to(x, y, t);
            // A pointer dragging an icon drags it at once (DragOptions.isMouseDrag); a finger past the slop before its
            // long press swipes as on the empty desktop.
            if !self.press_touch.get() && self.tracker.beyond_slop.get_untracked() {
                let from = self.tracker.press_position.get_untracked();
                if self.begin_item_drag(from.x, from.y, false, false) {
                    self.drag_controller.move_to(x, y, t);
                    return;
                }
            }
        }
        if !self.pull.borrow().pulling {
            let directions =
                drawer::directions(self.shell_state.drawer_state(&self.screen_name).name());
            let step = drawer::swipe_move(&mut self.swipe.borrow_mut(), x, y, t, directions, false);
            if let Some(step) = step {
                shade_pull::cancel(&mut self.pull.borrow_mut());
                if step.begin && !self.shell_state.begin_drawer_drag(&self.screen_name) {
                    drawer::swipe_cancel(&mut self.swipe.borrow_mut());
                    return;
                }
                self.shell_state.drag_drawer(&self.screen_name, step.pixels);
                return;
            }
        }
        let pulled = shade_pull::move_to(&mut self.pull.borrow_mut(), x, y, t);
        let Some(pulled) = pulled else {
            return;
        };
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let shade = &shell.shade_control;
        if pulled.begin {
            drawer::swipe_cancel(&mut self.swipe.borrow_mut());
            shade.begin_drag(&self.screen_name);
            if shade.drag_screen.get_untracked() != self.screen_name {
                shade_pull::cancel(&mut self.pull.borrow_mut());
                return;
            }
        }
        if shade.drag_screen.get_untracked() == self.screen_name {
            shade.move_drag(pulled.distance);
        }
    }

    /// `pointerRelease(x, y, t)`.
    fn pointer_release(&self, x: f64, y: f64, t: f64) {
        if self.feeding.get_untracked() {
            self.drag_controller.release(x, y, t);
            return;
        }
        if self.press_right.get() {
            self.tracker.cancel();
            return;
        }
        // A tap on an icon starts it (PressTracker's tap).
        self.tracker.release(x, y, t);
        let pulled = shade_pull::release(&mut self.pull.borrow_mut(), x, y, t);
        let swiped = drawer::swipe_release(&mut self.swipe.borrow_mut(), x, y, t);
        self.finish(pulled, swiped);
    }

    /// `pointerCancel()`.
    fn pointer_cancel(&self) {
        if self.feeding.get_untracked() {
            self.drag_controller.cancel();
            return;
        }
        self.tracker.cancel();
        // A cancelled touch (Qt or the compositor took it) decides nothing: a shade being pulled closes again
        // (SystemUI collapses on ACTION_CANCEL) and all apps settles where it is nearest, with no speed.
        let pulled = shade_pull::cancel(&mut self.pull.borrow_mut());
        let swiped = drawer::swipe_cancel(&mut self.swipe.borrow_mut());
        if pulled.pulled
            && let Some(shell) = self.shell.upgrade()
            && shell.shade_control.drag_screen.get_untracked() == self.screen_name
        {
            shell.shade_control.cancel_drag();
        }
        if swiped.dragged {
            self.shell_state.end_drawer_drag(&self.screen_name, 0.0);
        }
    }

    /// `finish(pulled, swiped)`: the shade settles by the finger's velocity (ShadeControl's is in logical pixels per
    /// second), all apps by its own.
    fn finish(&self, pulled: PullEnd, swiped: drawer::SwipeEnd) {
        if pulled.pulled
            && let Some(shell) = self.shell.upgrade()
            && shell.shade_control.drag_screen.get_untracked() == self.screen_name
        {
            shell.shade_control.end_drag(pulled.velocity * 1000.0);
        }
        if swiped.dragged {
            self.shell_state
                .end_drawer_drag(&self.screen_name, swiped.velocity);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use hypertk::core::EventLoop;
    use hypertk::core::geom::Point;
    use hypertk::input::MotionAction;
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::shell_state::DrawerMetrics;

    const SCREEN: &str = "HEADLESS-1";
    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn event_loop() -> EventLoop {
        EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
    }

    /// Runs the loop until `done` holds, at most 3 s.
    fn run_until(event_loop: &EventLoop, done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !done() {
            if Instant::now() > deadline {
                return false;
            }
            event_loop.dispatch(Some(ms(10))).expect("the loop");
        }
        true
    }

    struct Fixture {
        shell: Shell,
        profile: Rc<ScreenProfile>,
        /// The wallpaper's window (the face: the image and the video).
        wallpaper_window: HeadlessWindow,
        /// The desktop's window above it (the icons and the input).
        window: HeadlessWindow,
        content: Rc<WallpaperContent>,
    }

    /// The content of a 1280 × 720 screen's two windows at 1 px/dp, a pointer and no touchscreen.
    fn fixture() -> Fixture {
        let shell = ShellContext::headless(HeadlessOptions {
            input: Some(POINTER.to_owned()),
            ..HeadlessOptions::default()
        });
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let wallpaper_window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let window = HeadlessWindow::new(Size::new(1280.0, 720.0));
        let content = WallpaperContent::new(
            &shell,
            profile.clone(),
            &wallpaper_window.content_item(),
            &window.content_item(),
        );
        wallpaper_window.frame(ms(1000));
        window.frame(ms(1000));
        Fixture {
            shell,
            profile,
            wallpaper_window,
            window,
            content,
        }
    }

    fn opacity(f: &Fixture) -> f32 {
        f.content.face.opacity.get()
    }

    /// HyperWM's Home event on the fixture's screen: home with the windows gone (`Entered`), or back (`Left`), as
    /// embedded/events.rs writes it (a headless context has no compositor to ask).
    fn compositor_home(f: &Fixture, home: bool) {
        let state = &f.shell.shell_state;
        for set in [&state.home_screens, &state.home_entered] {
            set.update(|screens| {
                if home {
                    screens.insert(SCREEN.to_owned());
                } else {
                    screens.remove(SCREEN);
                }
            });
        }
    }

    fn desktop_raised(f: &Fixture) -> bool {
        f.shell
            .shell_state
            .desktop_raised
            .get()
            .get(SCREEN)
            .copied()
            .unwrap_or(false)
    }

    fn metrics(edge: Edge) -> DrawerMetrics {
        DrawerMetrics {
            edge,
            ..DrawerMetrics::default()
        }
    }

    #[test]
    fn at_rest_it_is_the_background_drawing_the_surface() {
        let f = fixture();
        let content = &f.content;
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::None);
        assert_eq!(content.color.get(), f.shell.theme.surface.get());
        assert_eq!(opacity(&f), 1.0);
        assert!(
            content.loader.loaded_item.get().is_some(),
            "drawWallpaper: the wallpaper is drawn"
        );
        // drawWallpaper off: another program draws it; the window stays, transparent, without the view.
        f.shell.settings.draw_wallpaper.set(false);
        assert_eq!(content.color.get(), Color::TRANSPARENT);
        assert!(content.loader.loaded_item.get().is_none());
        assert_eq!(content.grid.mode.get(), GridMode::Static);
    }

    /// ShellState's way up or down as the frame animation publishes it: `desktopRaised` and `raiseProgress`.
    fn set_raise(f: &Fixture, up: bool, progress: f64) {
        let state = &f.shell.shell_state;
        state.desktop_raised.update(|raised| {
            raised.insert(SCREEN.to_owned(), up);
        });
        state.raise_progress.update(|raise| {
            raise.insert(SCREEN.to_owned(), progress);
        });
    }

    fn scale(f: &Fixture) -> f32 {
        f.content.face.scale.get()
    }

    /// docs/SHELL-P7.md section 7.4: the wallpaper's window draws the wallpaper only; the desktop's icons and input are
    /// in the window above it, which is never raised over the windows.
    #[test]
    fn the_icons_and_input_are_in_the_desktop_window_and_nothing_is_raised() {
        let f = fixture();
        let content = &f.content;
        let parent_of = |item: &Item| item.parent().map(|parent| parent.id());
        assert_eq!(
            parent_of(&content.face),
            Some(f.wallpaper_window.content_item().id()),
            "the wallpaper's window holds the face"
        );
        assert_eq!(
            parent_of(&content.grid.item),
            Some(f.window.content_item().id()),
            "the icons are in the desktop's window, not in the face"
        );
        assert_eq!(
            parent_of(&content.input),
            Some(f.window.content_item().id()),
            "the input is the desktop window's"
        );
        // The shell state says raised (a fullscreen window and the shade out): the desktop stays where it is, whole,
        // and keeps drawing the wallpaper as at rest.
        set_raise(&f, true, 0.5);
        assert!(desktop_raised(&f));
        assert_eq!(scale(&f), 1.0);
        assert_eq!(opacity(&f), 1.0);
        assert_eq!(content.color.get(), f.shell.theme.surface.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::None);
    }

    #[test]
    fn home_takes_the_keyboard_and_going_back_lets_it_go() {
        let event_loop = event_loop();
        let f = fixture();
        let content = &f.content;
        // Home (HyperWM's) takes the keyboard, the desktop never raised: exclusively for a moment.
        compositor_home(&f, true);
        assert!(content.home.get());
        assert!(!desktop_raised(&f));
        assert!(content.taking_keyboard.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::Exclusive);
        // The windows back: the desktop lets the keyboard go at once.
        compositor_home(&f, false);
        assert!(!content.taking_keyboard.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::None);
        // Home again: on demand after the moment (600 ms) is over.
        compositor_home(&f, true);
        assert!(content.taking_keyboard.get());
        assert!(run_until(&event_loop, || !content.taking_keyboard.get()));
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::OnDemand);
    }

    #[test]
    fn keyboard_rules_follow_home_and_the_overlays() {
        let event_loop = event_loop();
        let f = fixture();
        let content = &f.content;
        let state = &f.shell.shell_state;
        // Raised but not home (a reveal over a fullscreen window): no keyboard.
        set_raise(&f, true, 1.0);
        assert!(desktop_raised(&f));
        assert!(!content.home.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::None);
        // Home on a desktop already raised: it takes the keyboard all the same.
        compositor_home(&f, true);
        assert!(content.taking_keyboard.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::Exclusive);
        assert!(run_until(&event_loop, || !content.taking_keyboard.get()));
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::OnDemand);
        // An overlay holding the keyboard keeps it exclusive, and a moment longer once it let go.
        state.hold_keyboard(SCREEN, "overlay", true);
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::Exclusive);
        state.hold_keyboard(SCREEN, "overlay", false);
        assert!(content.taking_keyboard.get());
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::Exclusive);
        assert!(run_until(&event_loop, || !content.taking_keyboard.get()));
        assert_eq!(content.keyboard.get(), KeyboardInteractivity::OnDemand);
    }

    #[test]
    fn a_cancelled_pull_closes_the_shade_and_all_apps_settles_with_no_speed() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let state = &f.shell.shell_state;
        let cancelled = Rc::new(RefCell::new(Vec::new()));
        let released = Rc::new(Cell::new(0));
        {
            let cancelled = cancelled.clone();
            shade
                .drag_cancelled
                .connect(move |screen| cancelled.borrow_mut().push(screen.clone()))
                .detach();
            let released = released.clone();
            shade
                .drag_released
                .connect(move |_| released.set(released.get() + 1))
                .detach();
        }
        // A quick pull of the shade, cancelled: ShadeControl.cancelDrag, no release.
        let slop = shade_pull::SLOP_DP;
        f.content.pointer_press(640.0, 200.0, 0.0, true, false);
        f.content.pointer_move(640.0, 200.0 + slop + 40.0, 16.0);
        f.content.pointer_move(640.0, 200.0 + slop + 120.0, 32.0);
        assert_eq!(shade.drag_screen.get(), SCREEN);
        f.content.pointer_cancel();
        assert_eq!(*cancelled.borrow(), [SCREEN]);
        assert_eq!(released.get(), 0);
        assert_eq!(shade.drag_screen.get(), "");
        // A quick swipe of all apps, cancelled: drawer.js's release rule with no speed from where it is.
        state.set_drawer_metrics(SCREEN, metrics(Edge::Right));
        let drawer_slop = drawer::TOUCH_SLOP_DP;
        f.content.pointer_press(900.0, 400.0, 100.0, true, false);
        f.content
            .pointer_move(900.0 - drawer_slop - 40.0, 400.0, 116.0);
        f.content
            .pointer_move(900.0 - drawer_slop - 160.0, 400.0, 132.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        let progress = state
            .drawer_progress
            .get()
            .get(SCREEN)
            .copied()
            .unwrap_or(0.0);
        f.content.pointer_cancel();
        let metrics = state.drawer_metrics_of(SCREEN);
        let expected = drawer::release_target(
            progress,
            0.0,
            0,
            drawer::fling_velocity(metrics.px_per_dp),
            drawer::success_progress(metrics.large_screen),
        );
        let target = match state.drawer_state(SCREEN) {
            DrawerState::Opening | DrawerState::Open => 1,
            DrawerState::Dragging => panic!("still dragging"),
            _ => 0,
        };
        assert_eq!(target, expected, "progress {progress}, no speed");
    }

    #[test]
    fn the_video_wallpaper_covers_the_image() {
        let f = fixture();
        let content = &f.content;
        let video = f.shell.video_wallpaper();
        // The view sits in the face, over the image's loader; the icons are in the desktop's window, which is over
        // the wallpaper's (docs/SHELL-P5.md, R5).
        let children = content.face.children();
        let position = |item: &Item| children.iter().position(|child| child == item);
        assert!(position(&content.video.item).is_some());
        assert!(position(&content.video.item) > position(&content.loader.item));
        assert_eq!(
            position(&content.grid.item),
            None,
            "the icons are not in the face"
        );
        // Off (the default): the image as before.
        assert!(!content.video.covering.get());
        assert!(content.loader.loaded_item.get().is_some());
        assert_eq!(content.color.get(), f.shell.theme.surface.get());
        // Enabled for every output (an empty list): the loader goes inactive, the window transparent.
        video.settings.enabled.set(true);
        assert!(content.video.covering.get(), "enabled covers the screen");
        assert!(!content.loader.active.get());
        assert!(content.loader.loaded_item.get().is_none());
        assert_eq!(content.color.get(), Color::TRANSPARENT);
        // Another output only: the image again.
        video.settings.outputs.set(vec!["OTHER-1".to_owned()]);
        assert!(!content.video.covering.get());
        assert!(content.loader.active.get());
        assert_eq!(content.color.get(), f.shell.theme.surface.get());
        video.settings.outputs.set(vec![SCREEN.to_owned()]);
        assert!(content.video.covering.get());
        video.settings.enabled.set(false);
        assert!(!content.video.covering.get());
        assert!(content.loader.loaded_item.get().is_some());
    }

    #[test]
    fn a_finger_swipes_all_apps_away_from_the_docks_edge() {
        let f = fixture();
        let state = &f.shell.shell_state;
        let slop = drawer::TOUCH_SLOP_DP;
        // The dock on the right: along x, to the left.
        state.set_drawer_metrics(SCREEN, metrics(Edge::Right));
        f.content.pointer_press(640.0, 400.0, 0.0, true, false);
        f.content.pointer_move(640.0, 400.0 - slop - 30.0, 16.0);
        assert_eq!(
            state.drawer_state(SCREEN),
            DrawerState::Closed,
            "up is across the axis"
        );
        f.content.pointer_cancel();
        f.content.pointer_press(640.0, 400.0, 100.0, true, false);
        f.content.pointer_move(640.0 - slop - 30.0, 400.0, 116.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        f.content.pointer_release(640.0 - slop - 60.0, 400.0, 132.0);
        assert_ne!(state.drawer_state(SCREEN), DrawerState::Dragging);
        state.close_app_drawer(SCREEN);
        state.move_drawer(
            SCREEN,
            0.0,
            drawer::ReleaseMotion {
                from: 0.0,
                duration: 0.0,
                curve: "linear",
            },
        );
        // The dock at the bottom: along y, upwards.
        state.set_drawer_metrics(SCREEN, metrics(Edge::Bottom));
        assert_eq!(f.content.swipe.borrow().axis, Axis::Y);
        f.content.pointer_press(640.0, 400.0, 200.0, true, false);
        f.content.pointer_move(640.0, 400.0 - slop - 30.0, 216.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Dragging);
        f.content.pointer_cancel();
        assert_ne!(state.drawer_state(SCREEN), DrawerState::Dragging);
    }

    #[test]
    fn a_finger_down_the_plain_desktop_pulls_the_shade() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let released = Rc::new(RefCell::new(Vec::new()));
        let sink = released.clone();
        shade
            .drag_released
            .connect(move |release| sink.borrow_mut().push(release.clone()))
            .detach();
        let slop = shade_pull::SLOP_DP;
        f.content.pointer_press(640.0, 200.0, 0.0, true, false);
        f.content.pointer_move(641.0, 200.0 + slop / 2.0, 16.0);
        assert_eq!(shade.drag_screen.get(), "", "within twice the touch slop");
        f.content.pointer_move(642.0, 200.0 + slop + 20.0, 32.0);
        assert_eq!(shade.drag_screen.get(), SCREEN);
        assert_eq!(shade.drag_distance.get(), 20.0, "one to one past the slop");
        f.content.pointer_move(642.0, 200.0 + slop + 50.0, 48.0);
        assert_eq!(shade.drag_distance.get(), 50.0);
        f.content.pointer_release(642.0, 200.0 + slop + 60.0, 64.0);
        assert_eq!(shade.drag_screen.get(), "");
        let released = released.borrow();
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].0, SCREEN);
        // ShadeControl's velocity is px/s: the finger went 10 px per 16 ms, about 625 px/s.
        assert!(released[0].1 > 300.0, "{}", released[0].1);
    }

    #[test]
    fn the_shade_is_pulled_only_on_the_plain_desktop() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let state = &f.shell.shell_state;
        let slop = shade_pull::SLOP_DP;
        state.open_app_drawer(SCREEN);
        assert!(!f.content.may_pull());
        f.content.pointer_press(640.0, 200.0, 0.0, true, false);
        f.content.pointer_move(640.0, 200.0 + slop + 40.0, 16.0);
        assert_eq!(shade.drag_screen.get(), "");
        f.content.pointer_cancel();
        state.close_all();
        state.move_drawer(
            SCREEN,
            0.0,
            drawer::ReleaseMotion {
                from: 0.0,
                duration: 0.0,
                curve: "linear",
            },
        );
        assert!(f.content.may_pull());
        // The shade open here, or dragged anywhere, or the session locked: no pull.
        state.open_shade(SCREEN, "");
        assert!(!f.content.may_pull());
        state.close_all();
        shade.begin_drag("OTHER-1");
        assert!(!f.content.may_pull());
        shade.end_drag(0.0);
        assert!(f.content.may_pull());
        // The icons take presses on the plain desktop with nothing else open on this screen.
        assert!(f.content.may_press_items());
        state.toggle_recents(SCREEN);
        assert!(!f.content.may_press_items());
        state.close_all();
        state.locked.set(true);
        assert!(!f.content.may_pull());
    }

    #[test]
    fn a_mouse_never_swipes() {
        let f = fixture();
        let state = &f.shell.shell_state;
        let shade = &f.shell.shade_control;
        state.set_drawer_metrics(SCREEN, metrics(Edge::Right));
        f.content.pointer_press(640.0, 200.0, 0.0, false, false);
        f.content.pointer_move(400.0, 500.0, 16.0);
        f.content.pointer_move(200.0, 600.0, 32.0);
        assert_eq!(state.drawer_state(SCREEN), DrawerState::Closed);
        assert_eq!(shade.drag_screen.get(), "");
        f.content.pointer_release(200.0, 600.0, 48.0);
        // The real mouse through the window's MouseArea, too.
        let window = &f.window;
        window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(640.0, 200.0),
            ms(3000),
        );
        window.mouse(
            MotionAction::Move,
            Button::Primary,
            Point::new(640.0, 500.0),
            ms(3016),
        );
        window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(640.0, 500.0),
            ms(3032),
        );
        assert_eq!(shade.drag_screen.get(), "");
        assert!(!f.content.touch_recently.get());
    }

    #[test]
    fn a_finger_through_the_window_pulls_the_shade_and_stops_the_hover() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        assert!(
            f.content.grid.hover_enabled.get(),
            "a pointer screen hovers"
        );
        let window = &f.window;
        let slop = shade_pull::SLOP_DP as f32;
        window.motion(
            MotionAction::Down,
            DeviceClass::TouchScreen,
            Point::new(300.0, 100.0),
            ms(4000),
        );
        assert!(f.content.touch_recently.get());
        assert!(
            !f.content.grid.hover_enabled.get(),
            "no hover right after a touch"
        );
        window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            Point::new(300.0, 100.0 + slop + 10.0),
            ms(4016),
        );
        window.motion(
            MotionAction::Move,
            DeviceClass::TouchScreen,
            Point::new(300.0, 100.0 + slop + 30.0),
            ms(4032),
        );
        assert_eq!(shade.drag_screen.get(), SCREEN);
        window.motion(
            MotionAction::Up,
            DeviceClass::TouchScreen,
            Point::new(300.0, 100.0 + slop + 40.0),
            ms(4048),
        );
        assert_eq!(shade.drag_screen.get(), "");
        // A right click on the empty desktop does nothing (no icon to lift).
        window.mouse(
            MotionAction::Down,
            Button::Secondary,
            Point::new(300.0, 300.0),
            ms(5000),
        );
        assert!(f.content.press_right.get());
        window.mouse(
            MotionAction::Up,
            Button::Secondary,
            Point::new(300.0, 300.0),
            ms(5050),
        );
        assert!(!f.shell.drag_controller.active.get());
    }

    #[test]
    fn a_played_finger_on_the_desktop_takes_the_same_way() {
        let f = fixture();
        let shade = &f.shell.shade_control;
        let slop = shade_pull::SLOP_DP;
        let play = |surface: &str, phase: PointerPhase, y: f64| {
            f.shell
                .shell_state
                .drawer_pointer_played
                .emit(PlayedPointer {
                    screen: SCREEN.to_owned(),
                    surface: surface.to_owned(),
                    phase,
                    x: 500.0,
                    y,
                });
        };
        // Another surface's finger is not the desktop's.
        play("dock", PointerPhase::Press, 100.0);
        play("dock", PointerPhase::Move, 100.0 + slop + 30.0);
        assert_eq!(shade.drag_screen.get(), "");
        play("desktop", PointerPhase::Press, 100.0);
        play("desktop", PointerPhase::Move, 100.0 + slop + 30.0);
        assert_eq!(shade.drag_screen.get(), SCREEN);
        assert_eq!(shade.drag_distance.get(), 30.0);
        play("desktop", PointerPhase::Cancel, 0.0);
        assert_eq!(shade.drag_screen.get(), "", "a cancel ends the pull");
        let _ = &f.profile;
    }
}
