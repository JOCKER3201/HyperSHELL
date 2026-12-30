// Ported from hyper-shell (Apache-2.0):
//   Core/KeepAwake.qml
// See LICENSES/Apache-2.0.txt.
//
// Keep awake, after DankMaterialShell's idle inhibitor (SessionService.idleInhibited, the Keep Awake tile with its
// durations, CcDurationActions): while on, the compositor does not go idle (no screen blanking, no locking on idle),
// until turned off or until a chosen time. It keeps the compositor from going idle, not the machine from suspending
// (no logind inhibitor is taken).
//
// PORT: the QML's 1x1 transparent surface with a Wayland idle inhibitor has no counterpart: the shell runs inside
// HyperWM (docs/SHELL-P7.md section 7.6), and while on it holds one idle inhibitor of the compositor
// (`Compositor::inhibit_idle`, "Keep awake"), which the compositor lists with the clients' (`IdleState`); it is given
// back when Keep awake goes off. When the compositor cannot take it (`NotSupported`) the idle policy is inactive in the
// compositor anyway (docs/EMBEDDED.md section 6.4). The settings are the keys `keep-awake` and `keep-awake-until`.
// `Qt.callLater(disable)` is the loop's idle callback. Headless (no compositor) nothing is held.
//
// Owner: p2-tiles-display; the compositor's inhibitor: shell-lock.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk::embedded::contract::InhibitorId;
use hypertk::embedded::services::Compositor;
use hypertk::{Memo, Prop, Subscription, Timer, batch};

use crate::context::Shell;
use crate::core::now_ms;
use crate::core::settings::Settings;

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
    /// The compositor (`None` headless), and the inhibitor held while on.
    compositor: Option<Compositor>,
    held: RefCell<Option<InhibitorId>>,
    /// Ends a timed keep awake: wakes at the time (at most a minute late, so a suspended machine catches up).
    timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<KeepAwake>,
}

impl KeepAwake {
    /// The singleton (`ShellContext::keep_awake`).
    pub fn new(shell: &Shell) -> Rc<KeepAwake> {
        let compositor = hypertk::embedded::current().map(|context| context.compositor().clone());
        KeepAwake::with_compositor(shell, compositor)
    }

    /// Keep awake on a compositor given (`None`: headless, nothing is held).
    pub(crate) fn with_compositor(shell: &Shell, compositor: Option<Compositor>) -> Rc<KeepAwake> {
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
        let timer = Timer::new();
        timer.repeat.set(true);
        timer.triggered_on_start.set(true);
        let this = Rc::new_cyclic(|this: &Weak<KeepAwake>| KeepAwake {
            timed,
            until_ms,
            on,
            now,
            keys,
            compositor,
            held: RefCell::new(None),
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
        // The QML's LazyLoader of the surface: the compositor's inhibitor while on.
        {
            let weak = self.this.clone();
            subscriptions.push(self.on.on_change(move |&on| {
                if let Some(this) = weak.upgrade() {
                    this.update_inhibitor(on);
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        self.update_inhibitor(self.on.get_untracked());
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

    /// The compositor's inhibitor while on; nothing headless.
    fn update_inhibitor(&self, wanted: bool) {
        let Some(compositor) = &self.compositor else {
            return;
        };
        let held = self.held.borrow_mut().take();
        if wanted && let Some(held) = held {
            // Already held: on again after a change that did not end it.
            *self.held.borrow_mut() = Some(held);
            return;
        }
        if let Some(held) = held
            && let Err(error) = compositor.uninhibit_idle(held)
        {
            log::debug!("keep awake: {error}");
        }
        if wanted {
            match compositor.inhibit_idle("Keep awake") {
                Ok(id) => *self.held.borrow_mut() = Some(id),
                Err(error) => log::warn!("keep awake: the compositor takes no inhibitor: {error}"),
            }
        }
    }

    /// The inhibitor the shell holds in the compositor (tests).
    #[cfg(test)]
    pub(crate) fn held(&self) -> Option<InhibitorId> {
        *self.held.borrow()
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        if let Some(held) = self.held.get_mut().take()
            && let Some(compositor) = &self.compositor
        {
            let _ = compositor.uninhibit_idle(held);
        }
    }
}

#[cfg(test)]
mod tests;
