// Ported from hyper-shell (Apache-2.0):
//   Modules/AppDrawer/DrawerWindow.qml
// See LICENSES/Apache-2.0.txt.
//
// The window of all apps on one screen: over the whole screen and over the frame, but drawing and taking input only in
// the frame's cutout for all apps, between the dock and the dock's edge, so that the dock beside it stays in sight and
// in reach, and so do the windows beyond it while all apps comes in. The window exists from the moment all apps starts
// to come in until it has settled closed; it takes the keyboard, for the search, once all apps comes in or is open, and
// keeps it while a finger holds it from there (a finger pulling it in leaves the keyboard where it was until it lets go:
// ShellState.drawerHoldsKeyboard). An icon dragged out of all apps keeps the window until the drag ends, also once all apps has closed
// under it (the spring-loaded hover over the dock): Wayland keeps the touch with the window it went down on, and the
// window feeds it to the drag (Core/DragController.qml); with all apps closed its input region is empty, so it takes no
// new touch.
//
// PORT: the `Loader` of the content is the content made when `used` turns true (and kept), its item filling the
// window's content item; the `mask` is the window's input region of the cutout's whole pixels.
//
// Owner: p3-drawer-navigation.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::home_items::Container;
use hyper_shell_logic::core::profile;
use hyper_shell_logic::geometry::Rect;
use hypertk::core::geom::{Color, Size};
use hypertk::input::InputEvent;
use hypertk::wayland_client::Proxy;
use hypertk::{
    Anchors, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo, Prop,
    Screen, Subscription,
};

use crate::app_drawer::app_drawer::AppDrawer;
use crate::app_drawer::drawer_content::DrawerContent;
use crate::context::Shell;
use crate::core::item_rect;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::core::shell_state::DrawerState;

/// `cloned!(a, b => expr)`: `expr` evaluated with clones of the named handles in scope (for closures that keep them).
macro_rules! cloned {
    ($($name:ident),+ => $body:expr) => {{
        $(let $name = $name.clone();)+
        $body
    }};
}

/// The namespace of the windows.
pub const NAMESPACE: &str = "hyper-shell:appdrawer";

/// All apps' window on one screen: overlay layer, all anchors, exclusive zone -1, namespace `hyper-shell:appdrawer`,
/// transparent; keyboard exclusive while all apps holds it (`ShellState::drawer_holds_keyboard`: once it comes in or is
/// open, and while a finger holds it from there), else none; input region the pixels
/// all apps' cutout covers in full (`Profile.pixelsInside(cutout)`); mapped from the moment all apps starts to come in
/// until it has settled closed, and while an icon lifted from it is dragged. Its `DrawerContent` is made when the
/// window first shows, then kept.
pub struct DrawerWindow {
    pub window: LayerWindow,
    /// `profile` (the window's own `ScreenProfile`).
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `drawerState`: `ShellState.drawerStates[screen] ?? closed`.
    pub drawer_state: Memo<DrawerState>,
    /// `progress`: `ShellState.drawerProgress[screen] ?? 0`.
    pub progress: Memo<f64>,
    /// `holdsKeyboard`: all apps holds the keyboard now (`ShellState::drawer_holds_keyboard`).
    #[allow(
        dead_code,
        reason = "contract member (docs/NEXT-PORT.md 4.4): DrawerWindow.qml's property; the window's keyboard binds the same memo"
    )]
    pub holds_keyboard: Memo<bool>,
    /// `cutout`: `profile.drawerGeometry(progress).drawer`.
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub cutout: Memo<Rect>,
    /// `dragSource`: an icon lifted from all apps on this screen is dragged (or flies to its place).
    #[allow(
        dead_code,
        reason = "contract member (docs/SHELL-P3.md): read by the tests and by later code, not by this binary"
    )]
    pub drag_source: Memo<bool>,
    /// `visible`.
    pub visible: Memo<bool>,
    /// `used`: the window has shown once (the content is made then and kept).
    pub used: Prop<bool>,
    /// `content` (`loader.item`), `None` until first used.
    pub content: RefCell<Option<Rc<DrawerContent>>>,
    drawer: Weak<AppDrawer>,
    /// The surface of the window's last keyboard enter: inside the compositor the window has no `wl_surface`, and a
    /// played key for an open folder or menu names this one (as `HomeOverlayWindow::key_surface`).
    keyboard_surface: Rc<RefCell<Option<Proxy>>>,
    _keyboard_enter: Subscription,
    _subscriptions: RefCell<Vec<Subscription>>,
}

/// The window's state as memos of a screen.
struct WindowState {
    drawer_state: Memo<DrawerState>,
    progress: Memo<f64>,
    holds_keyboard: Memo<bool>,
    cutout: Memo<Rect>,
    drag_source: Memo<bool>,
    visible: Memo<bool>,
}

impl WindowState {
    fn new(shell: &Shell, profile: &Rc<ScreenProfile>, screen_name: &str) -> WindowState {
        let state = shell.shell_state.clone();
        let dc = shell.drag_controller.clone();
        let name = screen_name.to_owned();
        let drawer_state = cloned!(state, name => Memo::new(move || {
            state.drawer_states.with(|all| all.get(&name).copied().unwrap_or(DrawerState::Closed))
        }));
        let progress = cloned!(state, name => Memo::new(move || {
            state.drawer_progress.with(|all| all.get(&name).copied().unwrap_or(0.0))
        }));
        // Whether all apps holds the keyboard now (ShellState.drawerHoldsKeyboard).
        let holds_keyboard =
            cloned!(state, name => Memo::new(move || state.drawer_holds_keyboard(&name)));
        let cutout = cloned!(profile, progress => Memo::new(move || profile.drawer_geometry(progress.get()).drawer));
        let drag_source = cloned!(dc, name => Memo::new(move || {
            dc.active.get()
                && dc.screen.get() == name
                && dc.source.with(|source| source.as_ref().is_some_and(|s| s.host == Container::AllApps))
        }));
        let visible = cloned!(drawer_state, progress, drag_source => Memo::new(move || {
            window_visible(drawer_state.get(), progress.get(), drag_source.get())
        }));
        WindowState {
            drawer_state,
            progress,
            holds_keyboard,
            cutout,
            drag_source,
            visible,
        }
    }
}

impl DrawerWindow {
    /// The window of a screen (`DrawerWindow { drawer: root }` in the module's `Variants`).
    pub fn new(
        shell: &Shell,
        drawer: &Rc<AppDrawer>,
        screen: &Screen,
    ) -> Result<Rc<DrawerWindow>, hypertk::Error> {
        let profile = ScreenProfile::new(shell, ScreenInfo::from_screen(screen));
        // Not read from the window's own screen: that is set again when the window appears, which would loop.
        let screen_name = screen.name();
        let state = WindowState::new(shell, &profile, &screen_name);
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen_name.clone()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        let holds_keyboard = state.holds_keyboard.clone();
        window
            .props()
            .keyboard
            .bind(move || window_keyboard(holds_keyboard.get()));
        // The pixels all apps' cutout covers in full; the ones at its edge are the frame's.
        let cutout = state.cutout.clone();
        window
            .input_region()
            .bind(move || Some(vec![item_rect(&input_region(&cutout.get()))]));
        let visible = state.visible.clone();
        window.visible().bind(move || visible.get());
        let root = window.content_item();
        let window = DrawerWindow::with_window(shell, drawer, profile, screen_name, state, window);
        window.attach(shell, &root);
        Ok(window)
    }

    fn with_window(
        _shell: &Shell,
        drawer: &Rc<AppDrawer>,
        profile: Rc<ScreenProfile>,
        screen_name: String,
        state: WindowState,
        window: LayerWindow,
    ) -> Rc<DrawerWindow> {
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
        Rc::new(DrawerWindow {
            window,
            profile,
            screen_name,
            drawer_state: state.drawer_state,
            progress: state.progress,
            holds_keyboard: state.holds_keyboard,
            cutout: state.cutout,
            drag_source: state.drag_source,
            visible: state.visible,
            used: Prop::new(false),
            content: RefCell::new(None),
            drawer: Rc::downgrade(drawer),
            keyboard_surface,
            _keyboard_enter: keyboard_enter,
            _subscriptions: RefCell::new(Vec::new()),
        })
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

    /// `onVisibleChanged: if (visible) used = true`, and the `Loader` (`active: win.used`) on `root`.
    fn attach(self: &Rc<Self>, shell: &Shell, root: &Item) {
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(self);
        subscriptions.push(self.visible.on_change(move |&visible| {
            if visible && let Some(window) = weak.upgrade() {
                window.used.set(true);
            }
        }));
        let (weak, creator, root) = (Rc::downgrade(self), Rc::downgrade(shell), root.clone());
        subscriptions.push(self.used.on_change(move |&used| {
            let (Some(window), Some(shell)) = (weak.upgrade(), creator.upgrade()) else {
                return;
            };
            if used && window.content.borrow().is_none() {
                let content = window.make_content(&shell, &root);
                *window.content.borrow_mut() = Some(content);
            }
        }));
        *self._subscriptions.borrow_mut() = subscriptions;
    }

    /// The `Loader`'s item: `DrawerContent { drawer; profile; drawerState; progress }` filling the window.
    fn make_content(&self, shell: &Shell, root: &Item) -> Rc<DrawerContent> {
        let content = DrawerContent::new(shell, self.drawer.clone(), self.profile.clone());
        let state = self.drawer_state.clone();
        content.drawer_state.bind(move || state.get());
        let progress = self.progress.clone();
        content.progress.bind(move || progress.get());
        root.add_child(&content.item);
        content.item.anchors().fill(Some(root));
        content
    }

    pub fn close(&self) {
        self.window.close();
    }
}

/// `visible`: `drawerState !== "closed" || progress > 0 || dragSource`.
pub fn window_visible(state: DrawerState, progress: f64, drag_source: bool) -> bool {
    state != DrawerState::Closed || progress > 0.0 || drag_source
}

/// `WlrLayershell.keyboardFocus`: exclusive while all apps holds the keyboard, else none.
pub fn window_keyboard(holds_keyboard: bool) -> KeyboardInteractivity {
    if holds_keyboard {
        KeyboardInteractivity::Exclusive
    } else {
        KeyboardInteractivity::None
    }
}

/// The input region (`mask: Region` of `Profile.pixelsInside(cutout)`), in the window's coordinates.
pub fn input_region(cutout: &Rect) -> Rect {
    profile::pixels_inside(cutout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};

    #[test]
    fn the_window_shows_while_all_apps_is_not_closed_or_an_icon_is_dragged() {
        assert!(!window_visible(DrawerState::Closed, 0.0, false));
        assert!(window_visible(DrawerState::Closed, 0.001, false));
        assert!(window_visible(DrawerState::Closed, 0.0, true));
        for state in [
            DrawerState::Opening,
            DrawerState::Open,
            DrawerState::Closing,
            DrawerState::Dragging,
        ] {
            assert!(window_visible(state, 0.0, false), "{state:?}");
        }
    }

    #[test]
    fn the_keyboard_is_exclusive_while_all_apps_holds_it() {
        assert_eq!(window_keyboard(true), KeyboardInteractivity::Exclusive);
        assert_eq!(window_keyboard(false), KeyboardInteractivity::None);
        // A drag from closed does not take it; all apps coming in does, and a finger holding it from there keeps it.
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HEADLESS-1".to_owned()],
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let state = WindowState::new(&shell, &profile, "HEADLESS-1");
        let keyboard = || window_keyboard(state.holds_keyboard.get());
        let shell_state = &shell.shell_state;
        assert_eq!(keyboard(), KeyboardInteractivity::None);
        assert!(shell_state.begin_drawer_drag("HEADLESS-1"));
        shell_state.drag_drawer("HEADLESS-1", 200.0);
        assert_eq!(state.drawer_state.get(), DrawerState::Dragging);
        assert_eq!(
            keyboard(),
            KeyboardInteractivity::None,
            "a finger pulling it in from closed leaves the keyboard where it was"
        );
        shell_state.drag_drawer("HEADLESS-1", 1.0e6);
        shell_state.end_drawer_drag("HEADLESS-1", 0.0);
        assert_eq!(state.drawer_state.get(), DrawerState::Open);
        assert_eq!(keyboard(), KeyboardInteractivity::Exclusive);
        assert!(shell_state.begin_drawer_drag("HEADLESS-1"));
        assert_eq!(
            keyboard(),
            KeyboardInteractivity::Exclusive,
            "held from open: kept"
        );
        shell_state.drag_drawer("HEADLESS-1", -1.0e6);
        shell_state.end_drawer_drag("HEADLESS-1", 0.0);
        assert!(matches!(
            state.drawer_state.get(),
            DrawerState::Closing | DrawerState::Closed
        ));
        assert_eq!(keyboard(), KeyboardInteractivity::None);
    }

    #[test]
    fn the_input_region_is_the_cutout_s_whole_pixels() {
        // Profile.pixelsInside: x, y ceiled; the far edges floored.
        assert_eq!(
            input_region(&Rect::new(10.4, 20.6, 100.3, 50.2)),
            Rect::new(11.0, 21.0, 99.0, 49.0)
        );
        assert_eq!(
            input_region(&Rect::new(0.5, 0.5, 0.4, 0.4)),
            Rect::new(1.0, 1.0, 0.0, 0.0)
        );
        assert_eq!(
            input_region(&Rect::new(16.0, 8.0, 1248.0, 600.0)),
            Rect::new(16.0, 8.0, 1248.0, 600.0)
        );
    }

    #[test]
    fn the_state_follows_shell_state_and_the_drag_controller() {
        let shell = ShellContext::headless(HeadlessOptions {
            screen_names: vec!["HEADLESS-1".to_owned()],
            ..HeadlessOptions::default()
        });
        let profile =
            ScreenProfile::new(&shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0));
        let state = WindowState::new(&shell, &profile, "HEADLESS-1");
        assert_eq!(state.drawer_state.get(), DrawerState::Closed);
        assert_eq!(state.progress.get(), 0.0);
        assert!(!state.visible.get());
        assert!(shell.shell_state.begin_drawer_drag("HEADLESS-1"));
        assert_eq!(state.drawer_state.get(), DrawerState::Dragging);
        assert!(!state.holds_keyboard.get(), "dragged from closed");
        assert!(state.visible.get());
        assert_eq!(state.cutout.get(), profile.drawer_geometry(0.0).drawer);
        assert!(!state.drag_source.get());
    }
}
