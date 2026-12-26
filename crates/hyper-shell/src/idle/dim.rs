// Ported from DankMaterialShell (MIT), HyperDE's tree:
//   quickshell/Modules/Lock/FadeOverlayWindow.qml (and FadeToLockWindow.qml, FadeToDpmsWindow.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: one overlay per screen serves the dim (to `dim-level`, 1000 ms OutCubic, no keyboard, input passes through
// nothing: any input is the policy's `Active` through the idle watches) and the fade before locking or before the
// displays go off (to black over `fade-seconds`, OutCubic, keyboard exclusive while fading so that a key press cancels
// it, as DMS's FocusScope does); the overlays are `LayerWindow`s made while a dim or fade runs.
//
// Owner: idle-policy.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::anim::Easing;
use hypertk::core::geom::{Color, Size};
use hypertk::core::{EventLoop, Registration, Timer};
use hypertk::input::{InputEvent, KeyState, MotionAction};
use hypertk::{
    Anchors, Anim, Behavior, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo,
    Prop, Rectangle, Signal, Subscription,
};

use super::policy::FadeKind;
use crate::context::{Shell, ShellContext};

/// The overlays' namespace.
pub const NAMESPACE: &str = "hyper-shell:idle-fade";
/// The dim's fade in, ms.
pub const DIM_IN_MS: u64 = 1000;
/// The dim's and a cancelled fade's fade out, ms.
pub const FADE_OUT_MS: u64 = 250;

/// Where OutCubic (`1 - (1 - t)^3`) reaches 0.99, DMS's completion threshold: `1 - 0.01^(1/3)`.
const COMPLETION_POINT: f64 = 0.784_559_772;

/// What the overlays show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Overlay {
    None,
    /// Dimmed to this opacity.
    Dim(f64),
    /// Fading to black, leading to this.
    Fade(FadeKind),
    /// Black, held (a fade to lock that completed holds until the lock screen is up, DMS's `holdsAfterCompletion`;
    /// a fade to displays-off holds until the displays come back).
    Black(FadeKind),
}

/// The dim and fade overlays on every screen.
pub struct FadeOverlays {
    /// What they show; the policy sets it through the functions below.
    pub overlay: Memo<Overlay>,
    /// The fade reached black (the policy's `FadeDone`).
    pub completed: Signal<FadeKind>,
    /// A key press or pointer press on an overlay (the policy's `Active`).
    pub input: Signal<()>,
    state: Prop<Overlay>,
    shell: Weak<ShellContext>,
    /// The black's opacity, animated on the app clock; every overlay's rectangle follows it.
    level: Prop<f32>,
    behavior: Behavior,
    /// One overlay per screen while something is shown, by screen name.
    windows: RefCell<Vec<OverlayWindow>>,
    /// The fade's completion, or the end of a fade out (which closes the windows).
    timer: RefCell<Option<Timer>>,
    /// A fade of 0 s completes from an idle callback.
    idle: RefCell<Option<Registration>>,
    screens: RefCell<Option<Subscription>>,
    this: Weak<FadeOverlays>,
}

/// One screen's overlay.
struct OverlayWindow {
    screen: String,
    window: LayerWindow,
    _rectangle: Rectangle,
    _input: Subscription,
}

impl OverlayWindow {
    fn close(self) {
        self.window.close();
    }
}

impl FadeOverlays {
    /// The overlays of `shell`'s screens (none in a headless context: `overlay` still changes, `completed` is emitted
    /// by a timer of the same duration, so the timeline tests run headless).
    pub fn new(shell: &Shell) -> Rc<FadeOverlays> {
        let state = Prop::new(Overlay::None);
        let level = Prop::new(0.0f32);
        let behavior = level.behavior(Anim::duration_ms(DIM_IN_MS).easing(Easing::OutCubic));
        let overlays = Rc::new_cyclic(|this: &Weak<FadeOverlays>| FadeOverlays {
            overlay: state.read_only(),
            completed: Signal::new(),
            input: Signal::new(),
            state,
            shell: Rc::downgrade(shell),
            level,
            behavior,
            windows: RefCell::new(Vec::new()),
            timer: RefCell::new(None),
            idle: RefCell::new(None),
            screens: RefCell::new(None),
            this: this.clone(),
        });
        // A screen that appears while an overlay is shown gets one too.
        let weak = overlays.this.clone();
        let subscription = shell.screen_names.on_change(move |_| {
            if let Some(overlays) = weak.upgrade() {
                overlays.sync_windows();
            }
        });
        *overlays.screens.borrow_mut() = Some(subscription);
        overlays
    }

    /// Dims to `level` (0.1 to 0.9), or undims.
    pub fn dim(&self, level: Option<f64>) {
        match level {
            Some(level) => {
                let level = level.clamp(0.1, 0.9);
                self.stop_timers();
                self.state.set(Overlay::Dim(level));
                self.sync_windows();
                self.animate(level as f32, Duration::from_millis(DIM_IN_MS));
            }
            None => {
                if matches!(self.state.get_untracked(), Overlay::Dim(_)) {
                    self.fade_out();
                }
            }
        }
    }

    /// Fades to black over `seconds` (0: black at once, `completed` emitted from an idle callback).
    pub fn fade(&self, kind: FadeKind, seconds: u32) {
        self.stop_timers();
        self.state.set(Overlay::Fade(kind));
        self.sync_windows();
        let weak = self.this.clone();
        let complete = move || {
            if let Some(overlays) = weak.upgrade()
                && overlays.state.get_untracked() == Overlay::Fade(kind)
            {
                overlays.state.set(Overlay::Black(kind));
                overlays.completed.emit(kind);
            }
        };
        if seconds == 0 {
            self.level.set_immediate(1.0);
            if let Some(event_loop) = EventLoop::current() {
                *self.idle.borrow_mut() = Some(event_loop.add_idle(complete));
            } else {
                complete();
            }
            return;
        }
        let duration = Duration::from_secs(u64::from(seconds));
        self.animate(1.0, duration);
        self.start_timer(duration.mul_f64(COMPLETION_POINT), complete);
    }

    /// Takes a running fade, a held black or the dim away (fading out over [`FADE_OUT_MS`]).
    pub fn cancel(&self) {
        if self.state.get_untracked() != Overlay::None {
            self.fade_out();
        }
    }

    /// Closes the windows (shutdown).
    pub fn close(&self) {
        self.stop_timers();
        self.state.set(Overlay::None);
        self.level.set_immediate(0.0);
        self.close_windows();
    }

    /// The screens that have an overlay now (tests).
    #[cfg(test)]
    pub(crate) fn window_screens(&self) -> Vec<String> {
        self.windows
            .borrow()
            .iter()
            .map(|window| window.screen.clone())
            .collect()
    }

    /// Fades the black out, then closes the windows.
    fn fade_out(&self) {
        self.stop_timers();
        self.state.set(Overlay::None);
        self.sync_windows_mode();
        let duration = Duration::from_millis(FADE_OUT_MS);
        self.animate(0.0, duration);
        let weak = self.this.clone();
        self.start_timer(duration, move || {
            if let Some(overlays) = weak.upgrade()
                && overlays.state.get_untracked() == Overlay::None
            {
                overlays.close_windows();
            }
        });
    }

    fn animate(&self, to: f32, duration: Duration) {
        self.behavior
            .set_anim(Anim::duration(duration).easing(Easing::OutCubic));
        self.level.set(to);
    }

    fn start_timer(&self, after: Duration, callback: impl FnMut() + 'static) {
        let Some(event_loop) = EventLoop::current() else {
            log::warn!("idle: the overlays have no event loop");
            return;
        };
        match Timer::new(&event_loop, callback) {
            Ok(timer) => {
                timer.start(after);
                *self.timer.borrow_mut() = Some(timer);
            }
            Err(error) => log::warn!("idle: the overlays' timer: {error}"),
        }
    }

    fn stop_timers(&self) {
        // Taken out first: dropping a timer from its own callback is allowed, a borrow across it is not.
        let timer = self.timer.borrow_mut().take();
        drop(timer);
        let idle = self.idle.borrow_mut().take();
        drop(idle);
    }

    fn close_windows(&self) {
        let windows = std::mem::take(&mut *self.windows.borrow_mut());
        for window in windows {
            window.close();
        }
    }

    /// One window per screen while something is shown (none headless).
    fn sync_windows(&self) {
        if self.state.get_untracked() == Overlay::None && self.timer.borrow().is_none() {
            self.close_windows();
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        if shell.app.is_none() {
            return;
        }
        let names = shell.screen_names.get_untracked();
        let gone: Vec<OverlayWindow> = {
            let mut windows = self.windows.borrow_mut();
            let (keep, gone) = std::mem::take(&mut *windows)
                .into_iter()
                .partition(|window| names.contains(&window.screen));
            *windows = keep;
            gone
        };
        for window in gone {
            window.close();
        }
        for name in names {
            if self
                .windows
                .borrow()
                .iter()
                .any(|window| window.screen == name)
            {
                continue;
            }
            match self.make_window(&shell, &name) {
                Ok(window) => self.windows.borrow_mut().push(window),
                Err(error) => log::warn!("idle: the overlay on {name}: {error}"),
            }
        }
        self.sync_windows_mode();
    }

    /// Dim: keyboard none and an empty input region; fade or black: keyboard exclusive and the whole window.
    fn sync_windows_mode(&self) {
        let takes_input = matches!(
            self.overlay.get_untracked(),
            Overlay::Fade(_) | Overlay::Black(_)
        );
        for window in self.windows.borrow().iter() {
            window.window.props().keyboard.set(if takes_input {
                KeyboardInteractivity::Exclusive
            } else {
                KeyboardInteractivity::None
            });
            window.window.window().input_region().set(if takes_input {
                None
            } else {
                Some(Vec::new())
            });
        }
    }

    fn make_window(&self, shell: &Shell, screen: &str) -> Result<OverlayWindow, hypertk::Error> {
        let window = LayerWindow::new(
            shell.app(),
            LayerWindowOptions {
                layer: Layer::Overlay,
                anchors: Anchors::ALL,
                size: Size::new(0.0, 0.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: Some(screen.to_owned()),
                ..LayerWindowOptions::default()
            },
        )?;
        window.color().set(Color::TRANSPARENT);
        let rectangle = Rectangle::new();
        rectangle.color.set(Color::BLACK);
        let content = window.content_item();
        content.add_child(&rectangle);
        rectangle.anchors().fill(Some(&content));
        {
            let level = self.level.clone();
            rectangle.opacity.bind(move || level.get());
        }
        let input = {
            let weak = self.this.clone();
            window.on_input(move |_, event| {
                let pressed = match event {
                    InputEvent::Key(key) => key.state == KeyState::Pressed,
                    InputEvent::Motion(motion) => matches!(
                        motion.action,
                        MotionAction::Down | MotionAction::PointerDown | MotionAction::ButtonPress
                    ),
                    _ => false,
                };
                if !pressed {
                    return;
                }
                if let Some(overlays) = weak.upgrade()
                    && matches!(
                        overlays.state.get_untracked(),
                        Overlay::Fade(_) | Overlay::Black(_)
                    )
                {
                    overlays.input.emit(());
                }
            })
        };
        Ok(OverlayWindow {
            screen: screen.to_owned(),
            window,
            _rectangle: rectangle,
            _input: input,
        })
    }
}

impl Drop for FadeOverlays {
    fn drop(&mut self) {
        self.close_windows();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::context::{HeadlessOptions, ShellContext};
    use crate::core::nm_connections::test_support::{event_loop, run_for, run_until};

    #[test]
    fn headless_overlays_dim_fade_hold_and_cancel() {
        let event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let overlays = FadeOverlays::new(&shell);
        let completed = Rc::new(RefCell::new(Vec::new()));
        let _completed = {
            let completed = completed.clone();
            overlays
                .completed
                .connect(move |kind| completed.borrow_mut().push(*kind))
        };
        assert_eq!(overlays.overlay.get(), Overlay::None);

        overlays.dim(Some(0.6));
        assert_eq!(overlays.overlay.get(), Overlay::Dim(0.6));
        // Headless: no windows.
        assert!(overlays.window_screens().is_empty());
        overlays.dim(None);
        assert_eq!(overlays.overlay.get(), Overlay::None);

        // A fade of 0 s completes from an idle callback, then holds black.
        overlays.fade(FadeKind::Lock, 0);
        assert_eq!(overlays.overlay.get(), Overlay::Fade(FadeKind::Lock));
        assert!(completed.borrow().is_empty(), "not before the loop runs");
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the completion",
            || !completed.borrow().is_empty(),
        );
        assert_eq!(*completed.borrow(), [FadeKind::Lock]);
        assert_eq!(overlays.overlay.get(), Overlay::Black(FadeKind::Lock));
        run_for(&event_loop, Duration::from_millis(50));
        assert_eq!(
            overlays.overlay.get(),
            Overlay::Black(FadeKind::Lock),
            "the black holds"
        );
        // `dim(None)` does not take a fade's black away; `cancel` does.
        overlays.dim(None);
        assert_eq!(overlays.overlay.get(), Overlay::Black(FadeKind::Lock));
        overlays.cancel();
        assert_eq!(overlays.overlay.get(), Overlay::None);

        // A cancelled fade never completes.
        overlays.fade(FadeKind::DisplaysOff, 0);
        overlays.cancel();
        run_for(&event_loop, Duration::from_millis(50));
        assert_eq!(*completed.borrow(), [FadeKind::Lock]);
        overlays.close();
        assert_eq!(overlays.overlay.get(), Overlay::None);
    }

    #[test]
    fn a_timed_fade_completes_where_out_cubic_reaches_0_99() {
        let event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let overlays = FadeOverlays::new(&shell);
        let started = std::time::Instant::now();
        overlays.fade(FadeKind::DisplaysOff, 1);
        run_until(
            &event_loop,
            Duration::from_secs(5),
            "the completion",
            || overlays.overlay.get() == Overlay::Black(FadeKind::DisplaysOff),
        );
        let took = started.elapsed();
        // 1 - (1 - t)^3 = 0.99 at t = 0.7846 (DMS completes at 0.99).
        assert!(took >= Duration::from_millis(780), "{took:?}");
        assert!(took < Duration::from_millis(1500), "{took:?}");
        let t: f64 = COMPLETION_POINT;
        assert!((1.0 - (1.0 - t).powi(3) - 0.99).abs() < 1e-6);
    }

    #[test]
    fn dim_levels_are_clamped() {
        let _event_loop = event_loop();
        let shell = ShellContext::headless(HeadlessOptions::default());
        let overlays = FadeOverlays::new(&shell);
        overlays.dim(Some(1.5));
        assert_eq!(overlays.overlay.get(), Overlay::Dim(0.9));
        overlays.dim(Some(0.0));
        assert_eq!(overlays.overlay.get(), Overlay::Dim(0.1));
    }
}
