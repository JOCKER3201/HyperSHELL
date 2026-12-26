// hyper-shell, no QML counterpart: what the idle policy and the screensaver need from the compositor, behind interfaces
// without Wayland types (docs/SHELL-P5.md, "Seams"; PORT-MAP P7: the embedded backend implements them in process):
// idle watches (ext-idle-notify-v1 on the client backend, through hypertk-svc-wayland's `IdleNotifier`) and display
// power (Hyprland 0.57.2's `hl.dsp.dpms` dispatcher on the client backend, the dispatch DankMaterialShell's
// HyprlandService sends; MIT, LICENSES/MIT-DankMaterialShell.txt).
//
// Owner: idle-policy.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use hypertk::{App, Memo, Prop, Subscription};

use crate::services::hyprland::HyprlandState;

/// Hyprland 0.57.2's Lua dispatch that turns every output off (`hlDpms`: `action` "disable", no `monitor`).
pub const DPMS_OFF_DISPATCH: &str = r#"hl.dsp.dpms({ action = "disable" })"#;
/// The same, turning every output on.
pub const DPMS_ON_DISPATCH: &str = r#"hl.dsp.dpms({ action = "enable" })"#;

/// An idle watch: idle once its timeout passed without input, active again on input. Dropping it destroys it.
pub struct IdleWatch {
    idle: Prop<bool>,
    #[allow(dead_code, reason = "held: dropping the watch destroys what it keeps")]
    keep: Box<dyn Any>,
}

impl IdleWatch {
    /// A watch whose state is `idle` (the source sets it), keeping `keep` (the protocol object, a timer) alive.
    pub fn new(idle: Prop<bool>, keep: Box<dyn Any>) -> IdleWatch {
        IdleWatch { idle, keep }
    }

    /// Whether it is idle now.
    #[allow(
        dead_code,
        reason = "part of the seam (docs/SHELL-P5.md section 4); the screensaver and the tests use it"
    )]
    pub fn is_idle(&self) -> bool {
        self.idle.get_untracked()
    }

    /// The state, tracked.
    #[allow(
        dead_code,
        reason = "part of the seam (docs/SHELL-P5.md section 4); the screensaver and the tests use it"
    )]
    pub fn idle(&self) -> Memo<bool> {
        self.idle.read_only()
    }

    /// Calls `handler` with each change (true: idled, false: resumed).
    pub fn on_change(&self, handler: impl Fn(&bool) + 'static) -> Subscription {
        self.idle.on_change(handler)
    }
}

/// The compositor's idle source.
pub trait IdleSource {
    /// Whether watches that ignore idle inhibitors exist (ext-idle-notify version 2).
    fn supports_input_only(&self) -> bool;

    /// A watch that turns idle after `timeout` without input; `honor_inhibitors` false counts input only (an error
    /// when [`IdleSource::supports_input_only`] is false). The error is a sentence for the log.
    fn watch(&self, timeout: Duration, honor_inhibitors: bool) -> Result<IdleWatch, String>;
}

/// The compositor's display power.
pub trait DisplayPower {
    /// Turns every output off (`false`) or on (`true`).
    fn set_on(&self, on: bool);

    /// Whether this backend can turn outputs off at all (`idle status`, the log).
    fn available(&self) -> bool;
}

/// The client backend's idle source: ext-idle-notify-v1 through hypertk-svc-wayland's `IdleNotifier` on the app's seat.
pub struct WaylandIdleSource {
    notifier: hypertk_svc_wayland::IdleNotifier,
}

impl WaylandIdleSource {
    /// Binds the notifier on the app's connection and seat; the error (no `ext_idle_notifier_v1`, no seat) is logged
    /// by the caller, which then runs without idle detection.
    pub fn connect(app: &App) -> Result<Rc<WaylandIdleSource>, String> {
        let seat = app
            .seat()
            .wl_seat()
            .ok_or_else(|| "the compositor gave no seat".to_owned())?;
        let notifier =
            hypertk_svc_wayland::IdleNotifier::new(&app.connection(), &app.globals(), &seat)
                .map_err(|error| format!("ext_idle_notifier_v1: {error}"))?;
        Ok(Rc::new(WaylandIdleSource { notifier }))
    }
}

impl IdleSource for WaylandIdleSource {
    fn supports_input_only(&self) -> bool {
        self.notifier.supports_input_idle()
    }

    fn watch(&self, timeout: Duration, honor_inhibitors: bool) -> Result<IdleWatch, String> {
        let watch = self
            .notifier
            .watch(timeout, honor_inhibitors)
            .map_err(|error| format!("an idle watch of {} ms: {error}", timeout.as_millis()))?;
        let idle = Prop::new(watch.is_idle());
        let subscription = {
            let idle = idle.clone();
            watch.subscribe(move |state| idle.set(*state))
        };
        Ok(IdleWatch::new(idle, Box::new((watch, subscription))))
    }
}

/// The client backend's display power: Hyprland's `dpms` dispatcher ([`DPMS_OFF_DISPATCH`], [`DPMS_ON_DISPATCH`])
/// through the shell's Hyprland adapter; outside Hyprland it is not available (logged once, nothing happens).
pub struct HyprlandDisplayPower {
    hyprland: Rc<HyprlandState>,
}

impl HyprlandDisplayPower {
    pub fn new(hyprland: &Rc<HyprlandState>) -> Rc<HyprlandDisplayPower> {
        Rc::new(HyprlandDisplayPower {
            hyprland: hyprland.clone(),
        })
    }
}

impl DisplayPower for HyprlandDisplayPower {
    fn set_on(&self, on: bool) {
        self.hyprland.dispatch(if on {
            DPMS_ON_DISPATCH
        } else {
            DPMS_OFF_DISPATCH
        });
    }

    fn available(&self) -> bool {
        self.hyprland.connected.get_untracked()
    }
}

/// Fakes for the unit tests of the idle policy and the screensaver.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};
    use std::time::Duration;

    use hypertk::Prop;
    use hypertk::core::{EventLoop, Timer};

    use super::{DisplayPower, IdleSource, IdleWatch};

    /// A compositor's idle notifier on the test's event loop: each watch turns idle when its timeout has passed since
    /// the last [`FakeIdleSource::input`] (or since it was made) on real timers of the loop; `input` resumes every
    /// idle watch and restarts every timer; while [`FakeIdleSource::set_inhibited`] holds, watches that honour
    /// inhibitors do not turn idle (their timers restart when it is released, as Hyprland counts again).
    pub(crate) struct FakeIdleSource {
        pub(crate) input_only: bool,
        state: RefCell<FakeState>,
    }

    struct FakeState {
        watches: Vec<Weak<FakeWatch>>,
        inhibited: Rc<Cell<bool>>,
    }

    struct FakeWatch {
        timeout: Duration,
        honor_inhibitors: bool,
        idle: Prop<bool>,
        timer: Timer,
        inhibited: Rc<Cell<bool>>,
    }

    impl FakeWatch {
        /// Counts again from now, unless an inhibitor holds a watch that honours it.
        fn restart(&self) {
            if self.honor_inhibitors && self.inhibited.get() {
                self.timer.stop();
            } else {
                self.timer.start(self.timeout);
            }
        }
    }

    impl FakeIdleSource {
        pub(crate) fn new(input_only: bool) -> Rc<FakeIdleSource> {
            Rc::new(FakeIdleSource {
                input_only,
                state: RefCell::new(FakeState {
                    watches: Vec::new(),
                    inhibited: Rc::new(Cell::new(false)),
                }),
            })
        }

        fn live(&self) -> Vec<Rc<FakeWatch>> {
            let mut state = self.state.borrow_mut();
            state.watches.retain(|watch| watch.strong_count() > 0);
            state.watches.iter().filter_map(Weak::upgrade).collect()
        }

        /// Input on the seat.
        pub(crate) fn input(&self) {
            for watch in self.live() {
                watch.restart();
                watch.idle.set(false);
            }
        }

        /// A compositor idle inhibitor appears or goes away.
        pub(crate) fn set_inhibited(&self, inhibited: bool) {
            self.state.borrow().inhibited.set(inhibited);
            for watch in self.live() {
                if watch.honor_inhibitors {
                    watch.restart();
                }
            }
        }

        /// The watches alive now: (timeout, honours inhibitors, idle), oldest first.
        pub(crate) fn watches(&self) -> Vec<(Duration, bool, bool)> {
            self.live()
                .iter()
                .map(|watch| {
                    (
                        watch.timeout,
                        watch.honor_inhibitors,
                        watch.idle.get_untracked(),
                    )
                })
                .collect()
        }
    }

    impl IdleSource for FakeIdleSource {
        fn supports_input_only(&self) -> bool {
            self.input_only
        }

        fn watch(&self, timeout: Duration, honor_inhibitors: bool) -> Result<IdleWatch, String> {
            if !honor_inhibitors && !self.input_only {
                return Err("watches that ignore inhibitors are not supported".to_owned());
            }
            let event_loop = EventLoop::current().ok_or("no event loop")?;
            let inhibited = self.state.borrow().inhibited.clone();
            let idle = Prop::new(false);
            let watch = Rc::new_cyclic(|weak: &Weak<FakeWatch>| {
                let weak = weak.clone();
                let timer = Timer::new(&event_loop, move || {
                    if let Some(watch) = weak.upgrade()
                        && !(watch.honor_inhibitors && watch.inhibited.get())
                    {
                        watch.idle.set(true);
                    }
                })
                .expect("a timer");
                FakeWatch {
                    timeout,
                    honor_inhibitors,
                    idle: idle.clone(),
                    timer,
                    inhibited,
                }
            });
            watch.restart();
            self.state.borrow_mut().watches.push(Rc::downgrade(&watch));
            Ok(IdleWatch::new(idle, Box::new(watch)))
        }
    }

    /// Records `set_on` calls: `"off"`, `"on"`.
    #[derive(Default)]
    pub(crate) struct RecordingDisplayPower {
        pub(crate) calls: RefCell<Vec<&'static str>>,
    }

    impl DisplayPower for RecordingDisplayPower {
        fn set_on(&self, on: bool) {
            self.calls.borrow_mut().push(if on { "on" } else { "off" });
        }

        fn available(&self) -> bool {
            true
        }
    }

    /// A headless context whose screens the test changes: `HeadlessOptions::screen_names` stays fixed for the
    /// context's life, so the fresh context's `screen_names` is replaced by `names` (made before anything follows it;
    /// `ShellState` keeps the fixed list, which these tests do not read).
    pub(crate) fn headless_with_screens(
        names: &[&str],
    ) -> (crate::context::Shell, Prop<Vec<String>>) {
        let screens = Prop::new(names.iter().map(|name| (*name).to_owned()).collect());
        let mut shell = crate::context::ShellContext::headless(crate::context::HeadlessOptions {
            screen_names: screens.get_untracked(),
            ..crate::context::HeadlessOptions::default()
        });
        Rc::get_mut(&mut shell)
            .expect("a fresh context has no other reference")
            .screen_names = screens.read_only();
        (shell, screens)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::fake::{FakeIdleSource, RecordingDisplayPower};
    use super::*;
    use crate::core::nm_connections::test_support::{event_loop, run_for, run_until};

    #[test]
    fn hyprland_display_power_dispatches_dpms() {
        let hyprland = HyprlandState::headless();
        let power = HyprlandDisplayPower::new(&hyprland);
        // Not connected to Hyprland: not available (the policy logs it once), the dispatch still goes out.
        assert!(!power.available());
        power.set_on(false);
        power.set_on(true);
        assert_eq!(hyprland.dispatched(), [DPMS_OFF_DISPATCH, DPMS_ON_DISPATCH]);
        // Hyprland 0.57.2's `hl.dsp.dpms` with `action` "disable" / "enable" and no monitor (every output).
        assert_eq!(DPMS_OFF_DISPATCH, r#"hl.dsp.dpms({ action = "disable" })"#);
        assert_eq!(DPMS_ON_DISPATCH, r#"hl.dsp.dpms({ action = "enable" })"#);
        hyprland.connected.set(true);
        assert!(power.available());
    }

    #[test]
    fn recording_display_power_records() {
        let power = RecordingDisplayPower::default();
        power.set_on(false);
        power.set_on(true);
        assert_eq!(*power.calls.borrow(), ["off", "on"]);
        assert!(power.available());
    }

    #[test]
    fn the_fake_source_idles_resumes_and_honours_inhibitors() {
        let event_loop = event_loop();
        let source = FakeIdleSource::new(true);
        let honouring = source.watch(Duration::from_millis(40), true).unwrap();
        let input_only = source.watch(Duration::from_millis(40), false).unwrap();
        let changes = Rc::new(std::cell::RefCell::new(Vec::new()));
        let _subscription = {
            let changes = changes.clone();
            honouring.on_change(move |&idle| changes.borrow_mut().push(idle))
        };
        assert!(!honouring.is_idle());
        run_until(&event_loop, Duration::from_secs(5), "idle", || {
            honouring.is_idle() && input_only.is_idle()
        });
        assert!(honouring.idle().get());
        source.input();
        assert!(!honouring.is_idle() && !input_only.is_idle());
        assert_eq!(*changes.borrow(), [true, false]);
        // An inhibitor holds the honouring watch only.
        source.set_inhibited(true);
        run_for(&event_loop, Duration::from_millis(120));
        assert!(!honouring.is_idle());
        assert!(input_only.is_idle());
        // Released: it counts again from then.
        source.set_inhibited(false);
        run_until(&event_loop, Duration::from_secs(5), "idle again", || {
            honouring.is_idle()
        });
        assert_eq!(
            source.watches(),
            [
                (Duration::from_millis(40), true, true),
                (Duration::from_millis(40), false, true)
            ]
        );
        drop(input_only);
        assert_eq!(source.watches().len(), 1, "a dropped watch is gone");
    }

    #[test]
    fn input_only_watches_need_support() {
        let _event_loop = event_loop();
        let source = FakeIdleSource::new(false);
        assert!(!source.supports_input_only());
        assert!(source.watch(Duration::from_secs(1), false).is_err());
        assert!(source.watch(Duration::from_secs(1), true).is_ok());
    }
}
