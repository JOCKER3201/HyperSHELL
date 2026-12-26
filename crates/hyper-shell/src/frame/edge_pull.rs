// Ported from hyper-shell (Apache-2.0):
//   Modules/Frame/EdgePull.qml
// See LICENSES/Apache-2.0.txt.
//
// PORT: the `PanelWindow` is a `LayerWindow` (overlay layer, anchored top, left and right, height `max(1,
// round(topBand))`, exclusive zone -1, no keyboard, namespace `hyper-shell:edge-pull`, transparent) whose `visible` is
// `shown` (HyperTK's `Window::visible` false destroys the surface, as Quickshell's does). The `MouseArea` is an
// exclusive `PointHandler` (every device: the strip takes the pixels for pointers too) on an item filling the window;
// the watching `PointHandler` that tells a finger or a pen from a pointer has no counterpart, since HyperTK's
// `PointEvent::device` says it. The press handling lives on that item, so that the tests put it on a headless window;
// a headless context (no `App`) makes no window.
//
// Owner: next-frame-dock (docs/NEXT-PORT.md).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::drag_motion;
use hypertk::core::geom::{Color, Size};
use hypertk::handlers::PointEvent;
use hypertk::input::{DeviceClass, DeviceSet};
use hypertk::{
    Anchors, Item, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    PointHandler, Prop, Subscription,
};

use crate::context::Shell;
use crate::core::screen_profile::ScreenProfile;
use crate::core::shell_state::ShellState;
use crate::services::hyprland::{CANCEL_LONG_PRESS_DISPATCH, HyprlandState};

/// The window's namespace.
pub const NAMESPACE: &str = "hyper-shell:edge-pull";

/// A pull from the top edge over a fullscreen window, on a screen with a touchscreen. Hyprland draws a window in its
/// fullscreen mode over the frame and the panel in it, so the pull that brings the shade down from the panel has nothing
/// to start on: while such a window covers the screen and the shell is not over it, this strip along the top edge, as
/// tall as the panel's band, takes the finger in the overlay layer, as Android's status bar takes the swipe from the
/// edge in immersive mode. A finger or a pen pulling down past the touch slop asks for the shade, which opens once the
/// shell has come up over the window (`ShellState::open_shade`); the shade does not follow the finger. A pointer does
/// nothing here.
pub struct EdgePull {
    pub profile: Rc<ScreenProfile>,
    /// `screenName`.
    pub screen_name: String,
    /// `visible`: `Inputs.touch && !ShellState.locked && ShellState.coveredByFullscreen(screenName) &&
    /// !ShellState.raised(screenName)`.
    pub shown: Memo<bool>,
    /// `pressY`: where the press went down, -1 while no finger is down here.
    pub press_y: Prop<f64>,
    /// `pulled`: this press has asked for the shade.
    pub pulled: Prop<bool>,
    shell_state: Rc<ShellState>,
    hyprland: Weak<HyprlandState>,
    /// The window, none on a headless context.
    window: Option<LayerWindow>,
    /// The `MouseArea` and its handlers.
    input: RefCell<Option<StripInput>>,
}

/// The `MouseArea` over the strip.
struct StripInput {
    item: Item,
    _pointer: PointHandler,
    _subscriptions: Vec<Subscription>,
}

impl EdgePull {
    /// The strip on the profile's screen; an error when its window cannot be made.
    pub fn new(shell: &Shell, profile: Rc<ScreenProfile>) -> Result<Rc<EdgePull>, hypertk::Error> {
        let screen_name = profile.screen.name.clone();
        let shown = {
            let (inputs, state, name) = (
                shell.inputs.clone(),
                shell.shell_state.clone(),
                screen_name.clone(),
            );
            Memo::new(move || {
                inputs.touch.get()
                    && !state.locked.get()
                    && state.covered_by_fullscreen(&name)
                    && !state.raised(&name)
            })
        };
        let window = match shell.app.as_ref() {
            Some(app) => Some(LayerWindow::new(
                app,
                LayerWindowOptions {
                    layer: Layer::Overlay,
                    anchors: Anchors::TOP | Anchors::LEFT | Anchors::RIGHT,
                    size: Size::new(0.0, strip_height(profile.top_band.get_untracked())),
                    exclusive_zone: -1,
                    keyboard: KeyboardInteractivity::None,
                    namespace: NAMESPACE.to_owned(),
                    output: Some(screen_name.clone()),
                    ..LayerWindowOptions::default()
                },
            )?),
            None => None,
        };
        let edge = Rc::new(EdgePull {
            profile: profile.clone(),
            screen_name,
            shown,
            press_y: Prop::new(-1.0),
            pulled: Prop::new(false),
            shell_state: shell.shell_state.clone(),
            hyprland: Rc::downgrade(&shell.services.hyprland),
            window,
            input: RefCell::new(None),
        });
        if let Some(window) = &edge.window {
            window.window().color().set(Color::TRANSPARENT);
            {
                let profile = profile.clone();
                window
                    .props()
                    .size
                    .bind(move || Size::new(0.0, strip_height(profile.top_band.get())));
            }
            {
                let shown = edge.shown.clone();
                window.window().visible().bind(move || shown.get());
            }
            edge.attach(&window.window().content_item());
        }
        Ok(edge)
    }

    /// Puts the `MouseArea` on `root`, filling it.
    fn attach(self: &Rc<Self>, root: &Item) {
        let item = Item::new();
        item.set_debug_name("EdgePull.input");
        root.add_child(&item);
        item.anchors().fill(Some(root));
        let pointer = PointHandler::new(&item);
        pointer.exclusive.set(true);
        pointer.accepted_devices.set(DeviceSet::ALL);
        let mut subscriptions = Vec::new();
        let weak = Rc::downgrade(self);
        subscriptions.push(pointer.pressed.connect(move |point: &PointEvent| {
            if let Some(edge) = weak.upgrade() {
                let touch = matches!(point.device, DeviceClass::TouchScreen | DeviceClass::Stylus);
                edge.press(f64::from(point.position.y), touch);
            }
        }));
        let weak = Rc::downgrade(self);
        subscriptions.push(pointer.moved.connect(move |point: &PointEvent| {
            if let Some(edge) = weak.upgrade() {
                edge.move_to(f64::from(point.position.y));
            }
        }));
        let weak = Rc::downgrade(self);
        subscriptions.push(pointer.released.connect(move |_| {
            if let Some(edge) = weak.upgrade() {
                edge.press_y.set(-1.0);
            }
        }));
        let weak = Rc::downgrade(self);
        subscriptions.push(pointer.canceled.connect(move |()| {
            if let Some(edge) = weak.upgrade() {
                edge.press_y.set(-1.0);
            }
        }));
        *self.input.borrow_mut() = Some(StripInput {
            item,
            _pointer: pointer,
            _subscriptions: subscriptions,
        });
    }

    /// `onPressed`: a finger's or a pen's press keeps its touch (HyperDE's Hyprland turns a finger resting half a
    /// second into a right click).
    fn press(&self, y: f64, touch: bool) {
        self.pulled.set(false);
        self.press_y.set(if touch { y } else { -1.0 });
        if self.press_y.get_untracked() >= 0.0
            && let Some(hyprland) = self.hyprland.upgrade()
        {
            hyprland.dispatch(CANCEL_LONG_PRESS_DISPATCH);
        }
    }

    /// `onPositionChanged`: past the touch slop downwards, the shade is asked for once.
    fn move_to(&self, y: f64) {
        let press_y = self.press_y.get_untracked();
        if press_y < 0.0
            || self.pulled.get_untracked()
            || y - press_y < self.profile.dp(drag_motion::TOUCH_SLOP_DP)
        {
            return;
        }
        self.pulled.set(true);
        self.shell_state
            .open_shade(&self.screen_name, "notifications");
    }

    /// Closes the window.
    pub fn close(&self) {
        if let Some(input) = self.input.borrow_mut().take() {
            input.item.destroy();
        }
        if let Some(window) = &self.window {
            window.close();
        }
    }
}

/// `implicitHeight`: `Math.max(1, Math.round(profile.topBand))`.
fn strip_height(top_band: f64) -> f32 {
    hyper_shell_logic::js::round(top_band).max(1.0) as f32
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hypertk::core::geom::Point;
    use hypertk::input::{Button, MotionAction};
    use hypertk::testing::HeadlessWindow;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::screen_profile::ScreenInfo;
    use crate::services::hyprland::{ClientInfo, MonitorPlace};

    const SCREEN: &str = "HEADLESS-1";
    const TOUCH: &str =
        r#"{"touch": true, "pointer": false, "keyboard": false, "tabletMode": false}"#;
    const POINTER: &str =
        r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn shell(input: &str) -> Shell {
        ShellContext::headless(HeadlessOptions {
            input: Some(input.to_owned()),
            ..HeadlessOptions::default()
        })
    }

    /// A window on the screen's active workspace in Hyprland's internal fullscreen mode `mode`.
    fn set_fullscreen(shell: &Shell, mode: u8) {
        let hyprland = &shell.services.hyprland;
        hyprland.monitor_places.set(vec![MonitorPlace {
            name: SCREEN.into(),
            x: 0.0,
            y: 0.0,
            active_workspace: 3,
        }]);
        hyprland.clients.set(vec![ClientInfo {
            address: "b2".into(),
            workspace: 3,
            hidden: false,
            floating: false,
            fullscreen: mode != 0,
            focus_history_id: 0,
            at: (0.0, 0.0),
            size: (1280.0, 720.0),
            class: "org.example.Video".into(),
            title: "Video".into(),
        }]);
        hyprland
            .fullscreen_modes
            .set(std::collections::BTreeMap::from([("b2".to_owned(), mode)]));
    }

    #[test]
    fn shown_needs_a_touchscreen_a_fullscreen_window_no_lock_and_the_shell_down() {
        let shell = shell(TOUCH);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let edge = EdgePull::new(&shell, profile).expect("headless: no window");
        assert!(edge.window.is_none());
        assert_eq!(edge.screen_name, SCREEN);
        assert!(!edge.shown.get(), "no fullscreen window");
        set_fullscreen(&shell, 1);
        assert!(
            !edge.shown.get(),
            "a maximized window leaves the panel shown"
        );
        set_fullscreen(&shell, 2);
        assert!(edge.shown.get());
        shell.shell_state.locked.set(true);
        assert!(!edge.shown.get(), "locked");
        shell.shell_state.locked.set(false);
        assert!(edge.shown.get());
        // The shell over the window (home): not needed.
        shell.shell_state.go_home(SCREEN);
        assert!(!edge.shown.get());
        shell.shell_state.leave_home(SCREEN);
        assert!(edge.shown.get());
        // Without a touchscreen there is no strip.
        let shell = self::shell(POINTER);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let edge = EdgePull::new(&shell, profile).expect("headless");
        set_fullscreen(&shell, 2);
        assert!(!edge.shown.get());
        edge.close();
    }

    #[test]
    fn the_strip_is_as_tall_as_the_panels_band() {
        assert_eq!(strip_height(24.4), 24.0);
        assert_eq!(strip_height(24.5), 25.0);
        assert_eq!(strip_height(0.0), 1.0);
        assert_eq!(strip_height(0.3), 1.0);
    }

    struct Strip {
        shell: Shell,
        window: HeadlessWindow,
        edge: Rc<EdgePull>,
        slop: f64,
    }

    /// The strip's `MouseArea` on a headless 1280 × 24 window.
    fn strip() -> Strip {
        let shell = shell(TOUCH);
        let profile = ScreenProfile::new(&shell, ScreenInfo::fixed(SCREEN, 1280.0, 720.0, 1.0));
        let slop = profile.dp(drag_motion::TOUCH_SLOP_DP);
        let edge = EdgePull::new(&shell, profile).expect("headless");
        let window = HeadlessWindow::new(Size::new(1280.0, 24.0));
        edge.attach(&window.content_item());
        window.frame(ms(16));
        Strip {
            shell,
            window,
            edge,
            slop,
        }
    }

    #[test]
    fn a_finger_pulling_down_past_the_slop_asks_for_the_shade_once() {
        let f = strip();
        let state = &f.shell.shell_state;
        let touch = |action, y: f32, t: u64| {
            f.window.motion(
                action,
                DeviceClass::TouchScreen,
                Point::new(600.0, y),
                ms(t),
            );
        };
        touch(MotionAction::Down, 4.0, 1000);
        assert_eq!(f.edge.press_y.get(), 4.0);
        assert!(!f.edge.pulled.get());
        assert_eq!(
            f.shell.services.hyprland.dispatched(),
            [CANCEL_LONG_PRESS_DISPATCH],
            "the finger keeps its touch"
        );
        // Within the slop: nothing (the strip is 24 px tall; the finger leaves it, the exclusive handler keeps it).
        touch(MotionAction::Move, 4.0 + f.slop as f32 - 1.0, 1016);
        assert_eq!(state.shade_screen.get(), "");
        touch(MotionAction::Move, 4.0 + f.slop as f32, 1032);
        assert!(f.edge.pulled.get());
        assert_eq!(state.shade_screen.get(), SCREEN);
        assert_eq!(state.shade_panel.get(), "notifications");
        // Asked once: a shade closed meanwhile is not asked for again by the same press.
        state.close_all();
        touch(MotionAction::Move, 80.0, 1048);
        assert_eq!(state.shade_screen.get(), "");
        touch(MotionAction::Up, 80.0, 1064);
        assert_eq!(f.edge.press_y.get(), -1.0);
        // A new press, cancelled by the compositor: pressY back to -1, nothing asked.
        touch(MotionAction::Down, 2.0, 2000);
        assert!(!f.edge.pulled.get());
        touch(MotionAction::Cancel, 2.0, 2016);
        assert_eq!(f.edge.press_y.get(), -1.0);
        assert_eq!(state.shade_screen.get(), "");
    }

    #[test]
    fn a_pen_pulls_too_and_a_mouse_does_nothing() {
        let f = strip();
        let state = &f.shell.shell_state;
        f.window.mouse(
            MotionAction::Down,
            Button::Primary,
            Point::new(600.0, 4.0),
            ms(1000),
        );
        assert_eq!(f.edge.press_y.get(), -1.0);
        f.window.mouse(
            MotionAction::Move,
            Button::Primary,
            Point::new(600.0, 100.0),
            ms(1016),
        );
        f.window.mouse(
            MotionAction::Up,
            Button::Primary,
            Point::new(600.0, 100.0),
            ms(1032),
        );
        assert_eq!(state.shade_screen.get(), "");
        assert!(f.shell.services.hyprland.dispatched().is_empty());
        f.window.motion(
            MotionAction::Down,
            DeviceClass::Stylus,
            Point::new(600.0, 4.0),
            ms(2000),
        );
        f.window.motion(
            MotionAction::Move,
            DeviceClass::Stylus,
            Point::new(600.0, 40.0),
            ms(2016),
        );
        assert_eq!(state.shade_screen.get(), SCREEN);
    }
}
