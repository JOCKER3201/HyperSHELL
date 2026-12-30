// hyper-shell, no QML counterpart: what the idle policy and the screensaver need from the compositor, behind interfaces
// without Wayland types (docs/SHELL-P5.md, "Seams"; PORT-MAP P7: the embedded backend implements them in process):
// idle watches and display power. The shell runs inside HyperWM (docs/SHELL-P7.md section 7.6), and the seams run on
// hypertk-svc-embed's `Compositor`: one idle timeout per watch (`add_idle_timeout`, its `IdleTimeout` events), the
// compositor's inhibitors from `idle_state()`, display power through `set_output_power` and activity through
// `notify_activity`.
//
// Owner: idle-policy; the compositor's source and display power: shell-lock.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hypertk::embedded::contract::idle::{IdleState, IdleTimeoutOptions, InhibitorKind};
use hypertk::embedded::contract::{Event, HostError, IdleTimeoutId};
use hypertk::embedded::services::{Change, Compositor};
use hypertk::{Memo, Prop, Subscription};

use super::InhibitorInfo;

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
    /// Whether watches that ignore idle inhibitors exist.
    fn supports_input_only(&self) -> bool;

    /// A watch that turns idle after `timeout` without input; `honor_inhibitors` false counts input only (an error
    /// when [`IdleSource::supports_input_only`] is false). The error is a sentence for the log.
    fn watch(&self, timeout: Duration, honor_inhibitors: bool) -> Result<IdleWatch, String>;

    /// Counts as user activity (org.freedesktop.ScreenSaver's `SimulateUserActivity`): the compositor starts its idle
    /// timers over. A source without a way to say so to the compositor does nothing.
    fn notify_activity(&self) {}

    /// The compositor's own idle inhibitors (clients' idle-inhibit surfaces and rules), when the backend lists them;
    /// the compositor honours them itself, so they are for `idle status` only.
    fn inhibitors(&self) -> Option<Memo<Vec<InhibitorInfo>>> {
        None
    }
}

/// The compositor's display power.
pub trait DisplayPower {
    /// Turns every output off (`false`) or on (`true`).
    fn set_on(&self, on: bool);

    /// Whether this backend can turn outputs off at all (`idle status`, the log).
    fn available(&self) -> bool;
}

/// Display power without a compositor (a headless context): not available, nothing happens.
pub struct NoDisplayPower;

impl DisplayPower for NoDisplayPower {
    fn set_on(&self, on: bool) {
        log::debug!("idle: no compositor to turn the displays {}", on_off(on));
    }

    fn available(&self) -> bool {
        false
    }
}

/// The embedded idle source (docs/SHELL-P7.md section 7.6): an idle timeout of the compositor per watch.
pub struct EmbeddedIdleSource {
    compositor: Compositor,
    /// The state of every registered timeout, set by the compositor's `IdleTimeout` events.
    states: Rc<RefCell<HashMap<IdleTimeoutId, Prop<bool>>>>,
    /// The compositor's inhibitors that are not the shell's own, as `idle status` lists them.
    listed: Prop<Vec<InhibitorInfo>>,
    _subscription: hypertk::core::Subscription,
}

impl EmbeddedIdleSource {
    /// An idle source over `compositor`, following its `IdleTimeout` and `IdleChanged` events.
    pub fn new(compositor: Compositor) -> Rc<EmbeddedIdleSource> {
        Rc::new_cyclic(|this: &Weak<EmbeddedIdleSource>| {
            let states: Rc<RefCell<HashMap<IdleTimeoutId, Prop<bool>>>> = Rc::default();
            let listed = Prop::new(listed_inhibitors(&compositor.idle_state()));
            let subscription = {
                let (states, listed, this) = (states.clone(), listed.clone(), this.clone());
                compositor.subscribe(move |change| match change {
                    Change::Event(Event::IdleTimeout(state)) => {
                        let prop = states.borrow().get(&state.id).cloned();
                        if let Some(prop) = prop {
                            prop.set(state.idle);
                        }
                    }
                    Change::Event(Event::IdleChanged(state)) => {
                        listed.set(listed_inhibitors(state));
                    }
                    Change::Reset => {
                        if let Some(source) = this.upgrade() {
                            listed.set(listed_inhibitors(&source.compositor.idle_state()));
                        }
                    }
                    _ => {}
                })
            };
            EmbeddedIdleSource {
                compositor,
                states,
                listed,
                _subscription: subscription,
            }
        })
    }
}

/// The compositor's active inhibitors for the status list: clients' surfaces and `idle_inhibit` rules; the shell's own
/// (Keep awake) are listed by the policy itself.
fn listed_inhibitors(state: &IdleState) -> Vec<InhibitorInfo> {
    state
        .inhibitors
        .iter()
        .filter(|inhibitor| inhibitor.active)
        .filter_map(|inhibitor| match &inhibitor.kind {
            InhibitorKind::Client { pid, visible, .. } if *visible => Some(InhibitorInfo {
                source: "compositor",
                app: if *pid > 0 {
                    format!("pid {pid}")
                } else {
                    String::new()
                },
                reason: "an idle inhibitor of a client".to_owned(),
            }),
            InhibitorKind::Client { .. } | InhibitorKind::Shell { .. } => None,
            InhibitorKind::Rule { mode, .. } => Some(InhibitorInfo {
                source: "compositor",
                app: String::new(),
                reason: format!("the idle_inhibit window rule ({mode})"),
            }),
            _ => Some(InhibitorInfo {
                source: "compositor",
                app: String::new(),
                reason: "an idle inhibitor".to_owned(),
            }),
        })
        .collect()
}

/// Removes a timeout from the compositor when its watch goes.
struct EmbeddedWatch {
    compositor: Compositor,
    states: Rc<RefCell<HashMap<IdleTimeoutId, Prop<bool>>>>,
    id: IdleTimeoutId,
}

impl Drop for EmbeddedWatch {
    fn drop(&mut self) {
        self.states.borrow_mut().remove(&self.id);
        if let Err(error) = self.compositor.remove_idle_timeout(self.id) {
            log::debug!("idle: removing a timeout: {error}");
        }
    }
}

impl IdleSource for EmbeddedIdleSource {
    fn supports_input_only(&self) -> bool {
        true
    }

    fn watch(&self, timeout: Duration, honor_inhibitors: bool) -> Result<IdleWatch, String> {
        let mut options = IdleTimeoutOptions::new(timeout);
        options.respect_inhibitors = honor_inhibitors;
        let id = self
            .compositor
            .add_idle_timeout(options)
            .map_err(|error| match error {
                HostError::NotSupported(_) => "the compositor offers no idle timeouts".to_owned(),
                error => format!("an idle timeout of {} ms: {error}", timeout.as_millis()),
            })?;
        let idle = Prop::new(false);
        self.states.borrow_mut().insert(id, idle.clone());
        let guard = EmbeddedWatch {
            compositor: self.compositor.clone(),
            states: self.states.clone(),
            id,
        };
        Ok(IdleWatch::new(idle, Box::new(guard)))
    }

    fn notify_activity(&self) {
        if let Err(error) = self.compositor.notify_activity() {
            log::debug!("idle: notifying activity: {error}");
        }
    }

    fn inhibitors(&self) -> Option<Memo<Vec<InhibitorInfo>>> {
        Some(self.listed.read_only())
    }
}

/// The embedded display power: every output's DPMS through `set_output_power` (docs/SHELL-P7.md section 7.6).
pub struct EmbeddedDisplayPower {
    compositor: Compositor,
}

impl EmbeddedDisplayPower {
    pub fn new(compositor: Compositor) -> Rc<EmbeddedDisplayPower> {
        Rc::new(EmbeddedDisplayPower { compositor })
    }
}

impl DisplayPower for EmbeddedDisplayPower {
    fn set_on(&self, on: bool) {
        for output in self.compositor.outputs() {
            if !output.enabled {
                continue;
            }
            if let Err(error) = self.compositor.set_output_power(output.id, on) {
                log::debug!("idle: powering {} {}: {error}", output.name, on_off(on));
            }
        }
    }

    fn available(&self) -> bool {
        self.compositor.host().is_some()
            && self.compositor.not_supported_count("set_output_power") == 0
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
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
    /// inhibitors do not turn idle (their timers restart when it is released, as HyperWM counts again).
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

    #[test]
    fn the_embedded_source_registers_one_timeout_per_watch() {
        use crate::idle::recording_host::{Call, RecordingHost};
        use hypertk::embedded::contract::idle::IdleTimeoutState;

        let host = RecordingHost::new();
        let compositor = host.compositor();
        let source = EmbeddedIdleSource::new(compositor.clone());
        assert!(source.supports_input_only());
        let honouring = source.watch(Duration::from_secs(30), true).unwrap();
        let input_only = source.watch(Duration::from_secs(5), false).unwrap();
        let calls = host.calls();
        assert_eq!(calls.len(), 2);
        let Call::AddIdleTimeout(first) = &calls[0] else {
            panic!("an idle timeout was expected, got {:?}", calls[0]);
        };
        assert_eq!(first.timeout, Duration::from_secs(30));
        assert!(first.respect_inhibitors);
        let Call::AddIdleTimeout(second) = &calls[1] else {
            panic!("an idle timeout was expected, got {:?}", calls[1]);
        };
        assert_eq!(second.timeout, Duration::from_secs(5));
        assert!(!second.respect_inhibitors);
        // The events set the watches' states, each by its timeout's id.
        let ids = host.timeouts();
        let changes = Rc::new(std::cell::RefCell::new(Vec::new()));
        let _subscription = {
            let changes = changes.clone();
            honouring.on_change(move |&idle| changes.borrow_mut().push(idle))
        };
        compositor.handle_event(&Event::IdleTimeout(IdleTimeoutState::new(ids[1], true)));
        assert!(input_only.is_idle() && !honouring.is_idle());
        compositor.handle_event(&Event::IdleTimeout(IdleTimeoutState::new(ids[0], true)));
        compositor.handle_event(&Event::IdleTimeout(IdleTimeoutState::new(ids[0], false)));
        assert_eq!(*changes.borrow(), [true, false]);
        // A dropped watch gives its timeout back, and its late events change nothing.
        host.clear_calls();
        drop(input_only);
        assert_eq!(host.calls(), [Call::RemoveIdleTimeout(ids[1])]);
        compositor.handle_event(&Event::IdleTimeout(IdleTimeoutState::new(ids[1], false)));
        assert_eq!(host.timeouts(), [ids[0]]);
        source.notify_activity();
        assert_eq!(host.calls().last(), Some(&Call::NotifyActivity));
    }

    #[test]
    fn the_embedded_source_reports_a_host_without_idle_timeouts() {
        use crate::idle::recording_host::RecordingHost;

        let host = RecordingHost::new();
        host.make_unsupported("add_idle_timeout");
        let source = EmbeddedIdleSource::new(host.compositor());
        let error = source.watch(Duration::from_secs(1), true).err().unwrap();
        assert_eq!(error, "the compositor offers no idle timeouts");
    }

    #[test]
    fn the_embedded_source_lists_the_compositors_inhibitors() {
        use crate::idle::recording_host::RecordingHost;

        let host = RecordingHost::new();
        let compositor = host.compositor();
        let source = EmbeddedIdleSource::new(compositor.clone());
        let listed = source.inhibitors().expect("the embedded source lists them");
        assert!(listed.get().is_empty());
        host.add_client_inhibitor(4242);
        // The shell's own inhibitor is Keep awake, which the policy lists itself.
        let _own = compositor.inhibit_idle("Keep awake").unwrap();
        compositor.handle_event(&Event::IdleChanged(host.idle()));
        let now = listed.get();
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].source, "compositor");
        assert_eq!(now[0].app, "pid 4242");
    }

    #[test]
    fn the_embedded_display_power_powers_every_enabled_output() {
        use crate::idle::recording_host::{Call, RecordingHost};
        use hypertk::embedded::contract::OutputId;

        let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, false), (1, "HDMI-A-1", 0, false)]);
        let power = EmbeddedDisplayPower::new(host.compositor());
        assert!(power.available());
        power.set_on(false);
        power.set_on(true);
        assert_eq!(
            host.calls(),
            [
                Call::SetOutputPower(OutputId(0), false),
                Call::SetOutputPower(OutputId(1), false),
                Call::SetOutputPower(OutputId(0), true),
                Call::SetOutputPower(OutputId(1), true),
            ]
        );
        // A host that cannot do it: not available from the first answer on, nothing else happens.
        let host = RecordingHost::with_outputs(&[(0, "DP-1", 0, false)]);
        host.make_unsupported("set_output_power");
        let power = EmbeddedDisplayPower::new(host.compositor());
        power.set_on(false);
        assert!(!power.available());
        assert!(host.calls().is_empty());
    }
}
