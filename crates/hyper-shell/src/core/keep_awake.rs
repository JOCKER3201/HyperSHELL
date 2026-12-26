// Ported from hyper-shell (Apache-2.0):
//   Core/KeepAwake.qml
// See LICENSES/Apache-2.0.txt.
//
// Keep awake, after DankMaterialShell's idle inhibitor (SessionService.idleInhibited, the Keep Awake tile with its
// durations, CcDurationActions): while on, the compositor does not go idle (no screen blanking, no locking on idle),
// until turned off or until a chosen time. The idle inhibitor needs a mapped surface, so a 1x1 transparent surface that
// takes no input and reserves nothing exists only while it is on; it keeps the compositor from going idle, not the
// machine from suspending (no logind inhibitor is taken).
//
// PORT: the 1x1 surface is a `LayerWindow` (bottom layer, anchors top and left, exclusive zone -1, empty input region,
// keyboard none, namespace `hyper-shell:keep-awake`, transparent) on `screen_names[0]`, made while on; the
// `IdleInhibitor` is hypertk-svc-wayland's `IdleInhibitors::inhibit` on its surface, made 500 ms after the window's
// first frame (svc-wayland's contract, section 7: an inhibitor made with the first frame did not count). The settings
// are the keys `keep-awake` and `keep-awake-until`. `Qt.callLater(disable)` is the loop's idle callback.
//
// Owner: p2-tiles-display.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk::core::geom::{Color, Size};
use hypertk::{
    Anchors, KeyboardInteractivity, Layer, LayerWindow, LayerWindowOptions, Memo, Prop,
    Subscription, Timer, batch,
};
use hypertk_svc_wayland::{IdleInhibitor, IdleInhibitors};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::settings::Settings;

/// The namespace of the keep-awake surface.
pub const NAMESPACE: &str = "hyper-shell:keep-awake";

/// How long the surface is shown before the inhibitor is made (svc-wayland's contract, section 7).
const INHIBIT_DELAY: Duration = Duration::from_millis(500);

/// Keep awake: while on, the compositor does not go idle, until turned off or until a chosen time.
pub struct KeepAwake {
    /// `timed`: `keep-awake-until > 0`.
    pub timed: Memo<bool>,
    /// `untilMs`.
    pub until_ms: Memo<f64>,
    /// `on`: on, and not past its time.
    pub on: Memo<bool>,
    /// `now`.
    pub now: Prop<f64>,
    keys: Rc<Settings>,
    shell: Weak<crate::context::ShellContext>,
    /// The LazyLoader's `active` with the screen it is on: `Some(screen)` while the surface should exist (`""` when
    /// there is no screen).
    surface_wanted: Memo<Option<String>>,
    surface: RefCell<Option<Surface>>,
    /// Ends a timed keep awake: wakes at the time (at most a minute late, so a suspended machine catches up).
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<KeepAwake>,
}

/// The 1x1 surface and its inhibitor.
struct Surface {
    window: LayerWindow,
    inhibitor: Rc<RefCell<Option<IdleInhibitor>>>,
    _first_frame: Option<hypertk::Subscription>,
    _delay: Rc<Cell<Option<hypertk::core::Timer>>>,
}

impl Surface {
    fn close(self) {
        self.inhibitor.borrow_mut().take();
        self.window.close();
    }
}

impl KeepAwake {
    /// The singleton (`ShellContext::keep_awake`).
    pub fn new(shell: &Shell) -> Rc<KeepAwake> {
        let keys = shell.settings.clone();
        let now = Prop::new(now_ms());
        let until_ms = {
            let keys = keys.clone();
            Memo::new(move || keys.keep_awake_until.get() as f64)
        };
        let timed = {
            let until_ms = until_ms.clone();
            Memo::new(move || until_ms.get() > 0.0)
        };
        // On, and not past its time (the timer turns it off then; this also covers a time that passed while the shell
        // was not running).
        let on = {
            let (keys, until_ms, now) = (keys.clone(), until_ms.clone(), now.clone());
            Memo::new(move || {
                keys.keep_awake.get() && (until_ms.get() <= 0.0 || until_ms.get() > now.get())
            })
        };
        let surface_wanted = {
            let (on, names) = (on.clone(), shell.screen_names.clone());
            Memo::new(move || {
                on.get()
                    .then(|| names.with(|names| names.first().cloned().unwrap_or_default()))
            })
        };
        let timer = Timer::new();
        timer.repeat.set(true);
        timer.triggered_on_start.set(true);
        let this = Rc::new_cyclic(|this: &Weak<KeepAwake>| KeepAwake {
            timed,
            until_ms,
            on,
            now,
            keys,
            shell: Rc::downgrade(shell),
            surface_wanted,
            surface: RefCell::new(None),
            timer,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        this.connect();
        this
    }

    fn connect(&self) {
        let mut subscriptions = Vec::new();
        // A new end time is counted from now, not from the last tick.
        {
            let now = self.now.clone();
            subscriptions.push(self.until_ms.on_change(move |_| now.set(now_ms())));
        }
        // Past its time: saved as off, once this change is through.
        {
            let weak = self.this.clone();
            subscriptions.push(self.on.on_change(move |&on| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                if !on && this.keys.keep_awake.get_untracked() {
                    let weak = this.this.clone();
                    let disable = move || {
                        if let Some(this) = weak.upgrade() {
                            this.disable();
                        }
                    };
                    match EventLoop::current() {
                        Some(event_loop) => event_loop.add_idle(disable).detach(),
                        None => disable(),
                    }
                }
            }));
        }
        {
            let (timed, keys) = (self.timed.clone(), self.keys.clone());
            self.timer
                .running
                .bind(move || timed.get() && keys.keep_awake.get());
            let (until_ms, now) = (self.until_ms.clone(), self.now.clone());
            self.timer.interval.bind(move || {
                let left = (until_ms.get() - now.get()).clamp(1000.0, 60000.0);
                Duration::from_millis(left as u64)
            });
            let now = self.now.clone();
            subscriptions.push(self.timer.triggered.connect(move |_| now.set(now_ms())));
        }
        // The LazyLoader.
        {
            let weak = self.this.clone();
            subscriptions.push(self.surface_wanted.on_change(move |wanted| {
                if let Some(this) = weak.upgrade() {
                    this.update_surface(wanted.clone());
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        self.update_surface(self.surface_wanted.get_untracked());
    }

    /// `enable(minutes)`: on for `minutes`, or until turned off with 0.
    pub fn enable(&self, minutes: f64) {
        // `Number(minutes) || 0`.
        let span = if minutes.is_nan() { 0.0 } else { minutes };
        let now = now_ms();
        self.now.set(now);
        let until = if span > 0.0 {
            now + span * 60000.0
        } else {
            0.0
        };
        // One assignment of `Settings.keepAwake` in the QML.
        batch(|| {
            self.keys.keep_awake.set(true);
            self.keys.keep_awake_until.set(until as i64);
        });
    }

    /// `disable()`.
    pub fn disable(&self) {
        batch(|| {
            self.keys.keep_awake.set(false);
            self.keys.keep_awake_until.set(0);
        });
    }

    /// `toggle(minutes)`.
    pub fn toggle(&self, minutes: f64) {
        if self.on.get_untracked() {
            self.disable();
        } else {
            self.enable(minutes);
        }
    }

    /// Whether the surface should exist now (tests: a headless context makes no window).
    #[cfg(test)]
    pub(crate) fn surface_wanted(&self) -> Option<String> {
        self.surface_wanted.get()
    }

    /// The surface while on, on the first screen; none otherwise.
    fn update_surface(&self, wanted: Option<String>) {
        if let Some(surface) = self.surface.borrow_mut().take() {
            surface.close();
        }
        let Some(screen) = wanted else {
            return;
        };
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        let Some(app) = shell.app.as_ref() else {
            return;
        };
        let window = match LayerWindow::new(
            app,
            LayerWindowOptions {
                layer: Layer::Bottom,
                anchors: Anchors::TOP | Anchors::LEFT,
                size: Size::new(1.0, 1.0),
                exclusive_zone: -1,
                keyboard: KeyboardInteractivity::None,
                namespace: NAMESPACE.to_owned(),
                output: (!screen.is_empty()).then_some(screen),
                ..LayerWindowOptions::default()
            },
        ) {
            Ok(window) => window,
            Err(error) => {
                log::warn!("keep awake: {error}");
                return;
            }
        };
        window.window().color().set(Color::TRANSPARENT);
        window.window().input_region().set(Some(Vec::new()));
        let inhibitors = match IdleInhibitors::new(&app.connection(), &app.globals()) {
            Ok(inhibitors) => Some(inhibitors),
            Err(error) => {
                log::warn!("keep awake: {error}");
                None
            }
        };
        let inhibitor: Rc<RefCell<Option<IdleInhibitor>>> = Rc::default();
        let delay: Rc<Cell<Option<hypertk::core::Timer>>> = Rc::default();
        // The inhibitor once the surface has been visible for a moment.
        let first_frame = inhibitors.map(|inhibitors| {
            let started = Rc::new(Cell::new(false));
            let (inhibitor, delay) = (inhibitor.clone(), delay.clone());
            window.on_frame(move |window, _| {
                if started.replace(true) {
                    return;
                }
                let Some(event_loop) = EventLoop::current() else {
                    return;
                };
                let (inhibitor, inhibitors) = (inhibitor.clone(), inhibitors.clone());
                let weak = window.window().downgrade();
                let made = hypertk::core::Timer::new(&event_loop, move || {
                    let Some(window) = weak.upgrade() else {
                        return;
                    };
                    if let Some(surface) = window.surface() {
                        *inhibitor.borrow_mut() = Some(inhibitors.inhibit(&surface));
                    }
                });
                match made {
                    Ok(timer) => {
                        timer.start(INHIBIT_DELAY);
                        delay.set(Some(timer));
                    }
                    Err(error) => log::warn!("keep awake: {error}"),
                }
            })
        });
        *self.surface.borrow_mut() = Some(Surface {
            window,
            inhibitor,
            _first_frame: first_frame,
            _delay: delay,
        });
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        if let Some(surface) = self.surface.get_mut().take() {
            surface.close();
        }
    }
}

#[cfg(test)]
mod tests;
