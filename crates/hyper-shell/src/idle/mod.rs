// hyper-shell, no QML counterpart: the shell's idle policy (docs/SHELL-P5.md, "The idle policy"): dimming, the
// screensaver's timeout, locking, the displays going off, suspending, with timeouts on AC and on battery, honouring idle
// inhibitors (the compositor's, Keep awake, org.freedesktop.ScreenSaver's, logind's `idle` block) and waking on input.
// The QML shell has none (Core/KeepAwake.qml only inhibits, Modules/Lock/LogindLock.qml answers an outside idle daemon
// through logind). It follows DankMaterialShell's IdleService.qml (MIT, LICENSES/MIT-DankMaterialShell.txt); the
// screensaver's idle timer keeps mpvbackground's rules (MIT, LICENSES/MIT-mpvbackground.txt).
//
// Owner: idle-policy.

pub mod dim;
pub mod gamepads;
pub mod keys;
pub mod policy;
#[cfg(test)]
pub(crate) mod recording_host;
pub mod screensaver_service;
pub mod settings;
pub mod source;
pub mod system;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Signal, Subscription};
use serde_json::{Value, json};

use self::dim::FadeOverlays;
use self::gamepads::GamepadActivity;
use self::policy::{FadeKind, PolicyAction, PolicyInput, Stage, Timeline, Timeouts};
use self::screensaver_service::{ScreenSaverRequest, ScreenSaverService};
use self::settings::IdleSettings;
use self::source::{
    DisplayPower, EmbeddedDisplayPower, EmbeddedIdleSource, IdleSource, IdleWatch, NoDisplayPower,
};
use self::system::IdleSystem;
use crate::context::Shell;
use crate::core::shell_state::ShellState;
use crate::shell::Module;

/// The IPC target.
pub const IPC_TARGET: &str = "idle";

/// The lock screen, as the policy reaches it (P4's Lock module through `ShellState`: `lock_requested`, `locked`).
#[derive(Clone)]
pub struct LockLink {
    /// The lock screen is up.
    pub locked: Memo<bool>,
    request: Rc<dyn Fn()>,
}

impl LockLink {
    /// A link from a `locked` state and a request function (tests).
    pub fn new(locked: Memo<bool>, request: impl Fn() + 'static) -> LockLink {
        LockLink {
            locked,
            request: Rc::new(request),
        }
    }

    /// `ShellState.locked` and `ShellState.lockRequested` (what `shell lock` emits; P4's Lock module answers it).
    pub fn from_shell_state(state: &Rc<ShellState>) -> LockLink {
        let weak = Rc::downgrade(state);
        LockLink::new(state.locked.read_only(), move || {
            if let Some(state) = weak.upgrade() {
                state.lock_requested.emit(());
            }
        })
    }

    /// Asks the lock screen to lock.
    pub fn request(&self) {
        (self.request)()
    }
}

/// What the policy asks of the screensaver module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreensaverCommand {
    /// org.freedesktop.ScreenSaver's `SetActive(true)`: the screensaver's `activate`.
    Activate,
    /// Hide it (mpvbackground's `deactivate`), with the reason for the log: "the displays went off", "the session
    /// locked", "SetActive(false)".
    Hide(&'static str),
}

/// One inhibitor of the gate, for `idle status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InhibitorInfo {
    /// `keep-awake`, `screensaver-dbus`, `logind`.
    pub source: &'static str,
    /// The application (D-Bus inhibitors), else "".
    pub app: String,
    pub reason: String,
}

/// What the policy is made of (the seams, docs/SHELL-P5.md "Seams"); tests pass fakes.
pub struct IdleParts {
    pub settings: Rc<IdleSettings>,
    /// `None`: no idle detection (the compositor has no notifier; logged once).
    pub source: Option<Rc<dyn IdleSource>>,
    pub display_power: Rc<dyn DisplayPower>,
    pub system: Rc<IdleSystem>,
    pub screensaver_service: Rc<ScreenSaverService>,
    pub gamepads: Rc<GamepadActivity>,
    pub lock: LockLink,
    /// Keep awake is on (`KeepAwake::on`).
    pub keep_awake: Memo<bool>,
}

/// The idle policy: a context singleton (`ShellContext::idle_policy`), its stages armed by the `Idle` module.
pub struct IdlePolicy {
    pub settings: Rc<IdleSettings>,
    /// On battery (UPower's `OnBattery`).
    pub on_battery: Memo<bool>,
    /// The timeouts of the power source.
    pub timeouts: Memo<Timeouts>,
    /// The explicit gate: the policy turned off (for its stages), Keep awake, D-Bus inhibitors, logind's `idle` block.
    pub inhibited: Memo<bool>,
    /// The gate's inhibitors.
    pub inhibitors: Memo<Vec<InhibitorInfo>>,
    /// The screensaver's idle timeout, seconds: the power source's `screensaver-*` value, 0 while Keep awake, a D-Bus
    /// inhibitor or logind's `idle` block holds, or while the lock screen is up (mpvbackground's `idle_timeout_secs`;
    /// the screensaver honours the compositor's inhibitors itself through its watch).
    pub screensaver_timeout: Memo<u32>,
    /// Set by the screensaver module: it is shown.
    pub screensaver_shown: Prop<bool>,
    /// The dim is on.
    pub dimmed: Memo<bool>,
    /// The policy turned the displays off.
    pub displays_off: Memo<bool>,
    /// Gamepad activity (forwarded from [`GamepadActivity`]; the screensaver's `Input::Gamepad`).
    pub gamepad: Signal<()>,
    /// How many gamepads are open.
    #[allow(
        dead_code,
        reason = "read by the screensaver's status (docs/SHELL-P5.md section 9)"
    )]
    pub gamepads: Memo<usize>,
    /// What the policy asks of the screensaver.
    pub screensaver_commands: Signal<ScreensaverCommand>,
    /// Since when the session has been idle, while [`IdlePolicy::track_idle_time`] is on and the policy runs.
    pub idle_since: Prop<Option<Instant>>,
    /// The stages are armed (`is_started`, as a property to follow).
    pub running: Prop<bool>,
    /// The idle source, shared with the screensaver (its idle timer and dismiss watch).
    pub source: Option<Rc<dyn IdleSource>>,
    runtime: Runtime,
}

/// What the policy runs on, besides its public members.
struct Runtime {
    display_power: Rc<dyn DisplayPower>,
    system: Rc<IdleSystem>,
    service: Rc<ScreenSaverService>,
    gamepad_activity: Rc<GamepadActivity>,
    lock: LockLink,
    overlays: Rc<FadeOverlays>,
    screen_names: Memo<Vec<String>>,
    timeline: RefCell<Timeline>,
    /// Inputs that arrived while another one was being handled (an action's effect), handled in order after it.
    queue: RefCell<VecDeque<PolicyInput>>,
    busy: Cell<bool>,
    watches: RefCell<Vec<StageWatch>>,
    /// The wake watch while the displays are off.
    wake: RefCell<Option<(IdleWatch, Subscription)>>,
    /// The watch that tells how long the session has been idle (org.hyperde.Shell.ScreenShield's
    /// `GetSessionIdleTime`), armed once something asks for it (`IdlePolicy::track_idle_time`).
    probe: RefCell<Option<(IdleWatch, Subscription)>>,
    track_idle_time: Cell<bool>,
    started: Cell<bool>,
    /// The policy turned the displays off (and turns them on when it stops).
    turned_off: Cell<bool>,
    dimmed: Prop<bool>,
    displays_off: Prop<bool>,
    /// How long a second of the settings lasts (tests shorten it).
    unit: Cell<Duration>,
    warned_no_source: Cell<bool>,
    told_no_display_power: Cell<bool>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<IdlePolicy>,
}

/// An armed stage.
struct StageWatch {
    stage: Stage,
    seconds: u32,
    _watch: IdleWatch,
    _subscription: Subscription,
}

/// The wake watch's timeout, in the settings' seconds.
const WAKE_SECONDS: u32 = 1;

impl IdlePolicy {
    /// The policy inside HyperWM (docs/SHELL-P7.md section 7.6): `EmbeddedIdleSource`, `EmbeddedDisplayPower`,
    /// `IdleSystem::connect_system(shell.hooks.session_id.as_deref())`, `ScreenSaverService::serve_session_on_claim()`,
    /// `GamepadActivity::watch(hooks.gamepad_root)`, `LockLink::from_shell_state`, `shell.keep_awake().on`; in a
    /// headless context the headless parts, no source and no display power.
    /// Nothing is armed until [`IdlePolicy::start`]; org.freedesktop.ScreenSaver's names are claimed then too (and
    /// given back by [`IdlePolicy::stop`]: review fix, a shell without the `Idle` module serves none of them).
    pub fn new(shell: &Shell) -> Rc<IdlePolicy> {
        let keep_awake = shell.keep_awake().on.clone();
        let lock = LockLink::from_shell_state(&shell.shell_state);
        let no_display_power: Rc<dyn DisplayPower> = Rc::new(NoDisplayPower);
        if shell.app.is_none() {
            let policy = IdlePolicy::with_parts(
                shell,
                IdleParts {
                    settings: IdleSettings::in_memory(),
                    source: None,
                    display_power: no_display_power,
                    system: IdleSystem::headless(),
                    screensaver_service: ScreenSaverService::headless(),
                    gamepads: GamepadActivity::headless(),
                    lock,
                    keep_awake,
                },
            );
            // A headless context has no compositor: nothing to warn about.
            policy.runtime.warned_no_source.set(true);
            return policy;
        }
        let (source, display_power, warned) = match hypertk::embedded::current() {
            // The compositor's own timeouts and display power.
            Some(context) => {
                let compositor = context.compositor();
                (
                    Some(EmbeddedIdleSource::new(compositor.clone()) as Rc<dyn IdleSource>),
                    EmbeddedDisplayPower::new(compositor.clone()) as Rc<dyn DisplayPower>,
                    false,
                )
            }
            None => {
                log::warn!("idle: no idle source: the shell does not run inside HyperWM");
                (None, no_display_power, true)
            }
        };
        let settings = shell
            .settings
            .source()
            .map_or_else(IdleSettings::in_memory, IdleSettings::open);
        log::debug!(
            "idle: the settings are {}",
            if settings.is_bound() {
                "bound to hyper-shell.lua"
            } else {
                "in memory"
            }
        );
        let policy = IdlePolicy::with_parts(
            shell,
            IdleParts {
                settings,
                source,
                display_power,
                system: IdleSystem::connect_system(shell.hooks.session_id.as_deref()),
                screensaver_service: ScreenSaverService::serve_session_on_claim(),
                gamepads: GamepadActivity::watch(shell.hooks.gamepad_root.clone()),
                lock,
                keep_awake,
            },
        );
        policy.runtime.warned_no_source.set(warned);
        policy
    }

    /// The policy made of `parts`.
    pub fn with_parts(shell: &Shell, parts: IdleParts) -> Rc<IdlePolicy> {
        let IdleParts {
            settings,
            source,
            display_power,
            system,
            screensaver_service: service,
            gamepads: gamepad_activity,
            lock,
            keep_awake,
        } = parts;
        let on_battery = system.on_battery.read_only();
        let timeouts = settings.timeouts_memo(on_battery.clone());
        let dbus_inhibited = service.inhibited();
        let idle_blocked = system.idle_blocked.read_only();
        let inhibited = {
            let (settings, keep_awake, dbus, idle_blocked) = (
                settings.clone(),
                keep_awake.clone(),
                dbus_inhibited.clone(),
                idle_blocked.clone(),
            );
            Memo::new(move || {
                !settings.enabled.get() || keep_awake.get() || dbus.get() || idle_blocked.get()
            })
        };
        let inhibitors = {
            let (keep_awake, list, hyperde, idle_blocked) = (
                keep_awake.clone(),
                service.inhibitors.clone(),
                service.hyperde_inhibitors.clone(),
                idle_blocked.clone(),
            );
            let compositor = source.as_ref().and_then(|source| source.inhibitors());
            Memo::new(move || {
                let mut inhibitors = Vec::new();
                if keep_awake.get() {
                    inhibitors.push(InhibitorInfo {
                        source: "keep-awake",
                        app: String::new(),
                        reason: "Keep awake is on".to_owned(),
                    });
                }
                list.with(|list| {
                    inhibitors.extend(list.iter().map(|inhibitor| InhibitorInfo {
                        source: "screensaver-dbus",
                        app: inhibitor.app.clone(),
                        reason: inhibitor.reason.clone(),
                    }))
                });
                hyperde.with(|list| {
                    inhibitors.extend(list.iter().map(|inhibitor| InhibitorInfo {
                        source: "hyperde",
                        app: inhibitor.app.clone(),
                        reason: inhibitor.reason.clone(),
                    }))
                });
                if let Some(compositor) = &compositor {
                    inhibitors.extend(compositor.get());
                }
                if idle_blocked.get() {
                    inhibitors.push(InhibitorInfo {
                        source: "logind",
                        app: String::new(),
                        reason: "an idle inhibitor lock".to_owned(),
                    });
                }
                inhibitors
            })
        };
        let dimmed = Prop::new(false);
        let displays_off = Prop::new(false);
        let screensaver_timeout = {
            let (keep_awake, dbus, idle_blocked, locked, off, timeouts) = (
                keep_awake.clone(),
                dbus_inhibited,
                idle_blocked,
                lock.locked.clone(),
                displays_off.clone(),
                timeouts.clone(),
            );
            Memo::new(move || {
                let held = keep_awake.get()
                    || dbus.get()
                    || idle_blocked.get()
                    || locked.get()
                    || off.get();
                if held { 0 } else { timeouts.get().screensaver }
            })
        };
        let screensaver_shown = Prop::new(false);
        {
            // org.freedesktop.ScreenSaver's GetActive is the screensaver shown.
            let shown = screensaver_shown.clone();
            service.active.bind(move || shown.get());
        }
        let timeline = Timeline::new(
            settings.fade_seconds.get_untracked(),
            settings.lock_before_suspend.get_untracked(),
        );
        Rc::new_cyclic(|this: &Weak<IdlePolicy>| IdlePolicy {
            on_battery,
            timeouts,
            inhibited,
            inhibitors,
            screensaver_timeout,
            screensaver_shown,
            dimmed: dimmed.read_only(),
            displays_off: displays_off.read_only(),
            gamepad: Signal::new(),
            gamepads: gamepad_activity.count.clone(),
            screensaver_commands: Signal::new(),
            idle_since: Prop::new(None),
            running: Prop::new(false),
            source,
            runtime: Runtime {
                display_power,
                system,
                service,
                gamepad_activity,
                lock,
                overlays: FadeOverlays::new(shell),
                screen_names: shell.screen_names.clone(),
                timeline: RefCell::new(timeline),
                queue: RefCell::new(VecDeque::new()),
                busy: Cell::new(false),
                watches: RefCell::new(Vec::new()),
                wake: RefCell::new(None),
                probe: RefCell::new(None),
                track_idle_time: Cell::new(false),
                started: Cell::new(false),
                turned_off: Cell::new(false),
                dimmed,
                displays_off,
                unit: Cell::new(Duration::from_secs(1)),
                warned_no_source: Cell::new(false),
                told_no_display_power: Cell::new(false),
                subscriptions: RefCell::new(Vec::new()),
                this: this.clone(),
            },
            settings,
        })
    }

    /// Arms the stages and follows the gate, the lock, the power source and the settings (the `Idle` module).
    pub fn start(self: &Rc<Self>) {
        let runtime = &self.runtime;
        if runtime.started.replace(true) {
            return;
        }
        self.running.set(true);
        // The state as it is now, without actions: nothing is dimmed, fading or off yet.
        {
            let mut timeline = Timeline::new(
                self.settings.fade_seconds.get_untracked(),
                self.settings.lock_before_suspend.get_untracked(),
            );
            for input in [
                PolicyInput::Inhibited(self.inhibited.get_untracked()),
                PolicyInput::Locked(runtime.lock.locked.get_untracked()),
                PolicyInput::SleepBlocked(runtime.system.sleep_blocked.get_untracked()),
                PolicyInput::ScreensaverShown(self.screensaver_shown.get_untracked()),
            ] {
                let _ = timeline.handle(input);
            }
            *runtime.timeline.borrow_mut() = timeline;
        }
        let mut subscriptions = Vec::new();
        let weak = runtime.this.clone();
        let on = |weak: &Weak<IdlePolicy>, input: fn(bool) -> PolicyInput| {
            let weak = weak.clone();
            move |value: &bool| {
                if let Some(policy) = weak.upgrade() {
                    policy.input(input(*value));
                }
            }
        };
        subscriptions.push(self.inhibited.on_change(on(&weak, PolicyInput::Inhibited)));
        subscriptions.push(
            runtime
                .lock
                .locked
                .on_change(on(&weak, PolicyInput::Locked)),
        );
        subscriptions.push(
            runtime
                .system
                .sleep_blocked
                .on_change(on(&weak, PolicyInput::SleepBlocked)),
        );
        subscriptions.push(
            self.screensaver_shown
                .on_change(on(&weak, PolicyInput::ScreensaverShown)),
        );
        // The inhibitors in the log.
        {
            let previous = RefCell::new(self.inhibitors.get_untracked());
            subscriptions.push(self.inhibitors.on_change(move |list: &Vec<InhibitorInfo>| {
                let old = previous.replace(list.clone());
                for inhibitor in list.iter().filter(|inhibitor| !old.contains(inhibitor)) {
                    log::info!(
                        "idle: inhibited by {} ({}: {})",
                        inhibitor.source,
                        inhibitor.app,
                        inhibitor.reason
                    );
                }
                for _ in old.iter().filter(|inhibitor| !list.contains(inhibitor)) {
                    log::info!("idle: inhibitor released");
                }
            }));
        }
        // A change of the timeouts, the fade, lock before suspend or the inhibitor rule re-arms.
        {
            fn reconfigure<T>(weak: &Weak<IdlePolicy>) -> impl Fn(&T) + 'static {
                let weak = weak.clone();
                move |_| {
                    if let Some(policy) = weak.upgrade() {
                        policy.reconfigure();
                    }
                }
            }
            subscriptions.push(self.timeouts.on_change(reconfigure(&weak)));
            subscriptions.push(self.settings.fade_seconds.on_change(reconfigure(&weak)));
            subscriptions.push(
                self.settings
                    .lock_before_suspend
                    .on_change(reconfigure(&weak)),
            );
            subscriptions.push(self.settings.honor_inhibitors.on_change(reconfigure(&weak)));
        }
        // Gamepads: forwarded to the screensaver, and activity for the policy.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.gamepad_activity.activity.connect(move |_| {
                if let Some(policy) = weak.upgrade() {
                    policy.gamepad.emit(());
                    policy.input(PolicyInput::Gamepad);
                }
            }));
        }
        // The overlays: a completed fade, input on a fade.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.overlays.completed.connect(move |_| {
                if let Some(policy) = weak.upgrade() {
                    policy.input(PolicyInput::FadeDone);
                }
            }));
        }
        {
            let weak = weak.clone();
            subscriptions.push(runtime.overlays.input.connect(move |_| {
                if let Some(policy) = weak.upgrade() {
                    policy.input(PolicyInput::Active);
                }
            }));
        }
        // org.freedesktop.ScreenSaver's requests.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.service.requests.connect(move |request| {
                let Some(policy) = weak.upgrade() else {
                    return;
                };
                match request {
                    ScreenSaverRequest::SetActive(true) => {
                        policy
                            .screensaver_commands
                            .emit(ScreensaverCommand::Activate);
                    }
                    ScreenSaverRequest::SetActive(false) => policy
                        .screensaver_commands
                        .emit(ScreensaverCommand::Hide("SetActive(false)")),
                    ScreenSaverRequest::Lock => {
                        log::info!("idle: lock requested");
                        policy.runtime.lock.request();
                    }
                }
            }));
        }
        // A monitor that appears while the displays are off is turned off too (DMS's `reapplyDpmsIfNeeded`).
        {
            let weak = weak.clone();
            subscriptions.push(runtime.screen_names.on_change(move |_| {
                if let Some(policy) = weak.upgrade()
                    && policy.runtime.turned_off.get()
                {
                    policy.runtime.display_power.set_on(false);
                }
            }));
        }
        *runtime.subscriptions.borrow_mut() = subscriptions;
        // org.freedesktop.ScreenSaver is served while the policy runs (a deferred service; the others serve already).
        runtime.service.claim();
        if self.source.is_none() && !runtime.warned_no_source.replace(true) {
            log::warn!("idle: no idle source: none was given");
        }
        self.rearm();
        self.sync_state();
        self.arm_probe();
    }

    /// Drops every watch, takes the overlays away and turns the displays on if the policy turned them off.
    pub fn stop(&self) {
        let runtime = &self.runtime;
        if !runtime.started.replace(false) {
            return;
        }
        self.running.set(false);
        let subscriptions = std::mem::take(&mut *runtime.subscriptions.borrow_mut());
        drop(subscriptions);
        let watches = std::mem::take(&mut *runtime.watches.borrow_mut());
        drop(watches);
        let wake = runtime.wake.borrow_mut().take();
        drop(wake);
        let probe = runtime.probe.borrow_mut().take();
        drop(probe);
        self.idle_since.set(None);
        runtime.queue.borrow_mut().clear();
        runtime.service.release();
        runtime.overlays.close();
        if runtime.turned_off.replace(false) {
            log::info!("idle: displays on");
            runtime.display_power.set_on(true);
        }
        // The session's idle hint the policy set goes back (logind's IdleAction would otherwise act on a stale hint).
        let hinted = {
            let timeline = runtime.timeline.borrow();
            timeline.displays_off() || timeline.screensaver_shown()
        };
        if hinted {
            runtime.system.set_idle_hint(false);
        }
        *runtime.timeline.borrow_mut() = Timeline::new(
            self.settings.fade_seconds.get_untracked(),
            self.settings.lock_before_suspend.get_untracked(),
        );
        hypertk::batch(|| {
            runtime.dimmed.set(false);
            runtime.displays_off.set(false);
        });
    }

    /// Starts telling how long the session has been idle ([`IdlePolicy::idle_seconds`]), for org.hyperde.Shell.
    /// ScreenShield's `GetSessionIdleTime`: one more watch of a second, which the policy arms while it runs.
    pub fn track_idle_time(&self) {
        self.runtime.track_idle_time.set(true);
        self.arm_probe();
    }

    /// How many whole seconds the session has been idle, 0 while it is not (as far as the idle time is tracked, with
    /// a second's resolution).
    pub fn idle_seconds(&self) -> u32 {
        self.idle_since.get_untracked().map_or(0, |since| {
            u32::try_from(since.elapsed().as_secs()).unwrap_or(u32::MAX)
        })
    }

    /// `SimulateUserActivity`: counts as input. The compositor starts its idle timers over where it can, the policy
    /// resumes (a fade is cancelled, the displays come on) and the screensaver goes away; the lock stays.
    pub fn simulate_activity(&self) {
        if let Some(source) = &self.source {
            source.notify_activity();
        }
        self.idle_since.set(None);
        if self.runtime.started.get() {
            self.input(PolicyInput::Active);
            self.screensaver_commands
                .emit(ScreensaverCommand::Hide("SimulateUserActivity"));
        }
    }

    /// The probe watch, once tracking is asked for and the policy runs.
    fn arm_probe(&self) {
        let runtime = &self.runtime;
        if !runtime.started.get()
            || !runtime.track_idle_time.get()
            || runtime.probe.borrow().is_some()
        {
            return;
        }
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let timeout = runtime.unit.get() * WAKE_SECONDS;
        match source.watch(timeout, !source.supports_input_only()) {
            Ok(watch) => {
                let idle_since = self.idle_since.clone();
                let subscription = watch.on_change(move |&idle| {
                    idle_since.set(idle.then(|| {
                        Instant::now()
                            .checked_sub(timeout)
                            .unwrap_or_else(Instant::now)
                    }));
                });
                *runtime.probe.borrow_mut() = Some((watch, subscription));
            }
            Err(error) => log::warn!("idle: the idle time probe: {error}"),
        }
    }

    /// Whether the stages are armed.
    pub fn is_started(&self) -> bool {
        self.runtime.started.get()
    }

    /// `idle status`: docs/SHELL-P5.md, "IPC".
    pub fn status(&self) -> serde_json::Value {
        let runtime = &self.runtime;
        let timeline = runtime.timeline.borrow().clone();
        let timeouts = self.timeouts.get_untracked();
        let on_battery = self.on_battery.get_untracked();
        let fading = match timeline.fading() {
            None => Value::Null,
            Some(FadeKind::Lock) => json!("lock"),
            Some(FadeKind::DisplaysOff) => json!("displays-off"),
        };
        let inhibitors: Vec<Value> = self
            .inhibitors
            .get_untracked()
            .into_iter()
            .map(|inhibitor| {
                json!({"app": inhibitor.app, "reason": inhibitor.reason, "source": inhibitor.source})
            })
            .collect();
        let watches: Vec<String> = runtime
            .watches
            .borrow()
            .iter()
            .map(|watch| format!("{}:{}", watch.stage.name(), watch.seconds))
            .collect();
        let suspend_action = hypertk::untracked(|| self.settings.suspend_action(on_battery));
        json!({
            "dimmed": self.dimmed.get_untracked(),
            "display_power": runtime.display_power.available(),
            "displays_off": self.displays_off.get_untracked(),
            "enabled": self.settings.enabled.get_untracked(),
            "fading": fading,
            "idle_source": self.source.is_some(),
            "inhibited": self.inhibited.get_untracked(),
            "inhibitors": inhibitors,
            "locked": runtime.lock.locked.get_untracked(),
            "on_battery": on_battery,
            "screensaver_timeout": self.screensaver_timeout.get_untracked(),
            "sleep_blocked": runtime.system.sleep_blocked.get_untracked(),
            "started": self.is_started(),
            "state": timeline.state_name(),
            "suspend_action": suspend_action.nick(),
            "timeouts": {
                "dim": timeouts.dim,
                "displays_off": timeouts.displays_off,
                "lock": timeouts.lock,
                "locked_displays_off": timeouts.locked_displays_off,
                "screensaver": timeouts.screensaver,
                "suspend": timeouts.suspend,
            },
            "watches": watches,
        })
    }

    /// Registers the target `idle` (`status(): string`).
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        let weak = Rc::downgrade(self);
        handler.function("status", &[], IpcType::String, move |_| {
            match weak.upgrade() {
                Some(policy) => IpcValue::String(crate::ipc::js_json(&policy.status())),
                None => IpcValue::Void,
            }
        });
        handler
    }

    /// Makes a second of the settings last `unit` (the headless tests' 50–200 ms timelines).
    #[cfg(test)]
    pub(crate) fn set_time_unit(&self, unit: Duration) {
        self.runtime.unit.set(unit);
    }

    /// The overlays (tests).
    #[cfg(test)]
    pub(crate) fn overlays(&self) -> &Rc<FadeOverlays> {
        &self.runtime.overlays
    }

    /// The armed stages as `idle status` names them (tests).
    #[cfg(test)]
    pub(crate) fn watch_names(&self) -> Vec<String> {
        self.status()["watches"]
            .as_array()
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `configure` with the settings, then `Reconfigured`.
    fn reconfigure(&self) {
        self.runtime.timeline.borrow_mut().configure(
            self.settings.fade_seconds.get_untracked(),
            self.settings.lock_before_suspend.get_untracked(),
        );
        self.input(PolicyInput::Reconfigured);
    }

    /// Handles `input` now, or after the input being handled (an action's effect can be an input).
    fn input(&self, input: PolicyInput) {
        let runtime = &self.runtime;
        if !runtime.started.get() {
            return;
        }
        runtime.queue.borrow_mut().push_back(input);
        if runtime.busy.replace(true) {
            return;
        }
        loop {
            let next = runtime.queue.borrow_mut().pop_front();
            let Some(input) = next else {
                break;
            };
            hypertk::batch(|| self.handle(input));
        }
        runtime.busy.set(false);
    }

    fn handle(&self, input: PolicyInput) {
        let runtime = &self.runtime;
        if !runtime.started.get() {
            return;
        }
        if let PolicyInput::StageIdle(stage) = input {
            log::info!(
                "idle: {} after {} s",
                stage.name(),
                self.timeouts.get_untracked().of(stage)
            );
        }
        let actions = runtime.timeline.borrow_mut().handle(input);
        let reason = if input == PolicyInput::Locked(true) {
            "the session locked"
        } else {
            "the displays went off"
        };
        for action in actions {
            self.apply(action, reason);
        }
        if input == PolicyInput::StageIdle(Stage::Suspend) {
            let timeline = runtime.timeline.borrow();
            if timeline.suspend_pending() && timeline.sleep_blocked() {
                log::info!("idle: suspend held back: sleep is blocked");
            }
        }
        self.sync_state();
    }

    fn apply(&self, action: PolicyAction, hide_reason: &'static str) {
        let runtime = &self.runtime;
        match action {
            PolicyAction::Dim(true) => {
                log::info!("idle: dimmed");
                runtime
                    .overlays
                    .dim(Some(self.settings.dim_level.get_untracked()));
            }
            PolicyAction::Dim(false) => runtime.overlays.dim(None),
            PolicyAction::StartFade(kind) => runtime
                .overlays
                .fade(kind, self.settings.fade_seconds.get_untracked()),
            PolicyAction::CancelFade => runtime.overlays.cancel(),
            PolicyAction::Lock => {
                log::info!("idle: lock requested");
                runtime.lock.request();
            }
            PolicyAction::DisplaysOff => {
                if !runtime.display_power.available()
                    && !runtime.told_no_display_power.replace(true)
                {
                    log::info!("idle: displays cannot be turned off here");
                }
                log::info!("idle: displays off");
                runtime.display_power.set_on(false);
                runtime.turned_off.set(true);
            }
            PolicyAction::DisplaysOn => {
                log::info!("idle: displays on");
                runtime.display_power.set_on(true);
                runtime.turned_off.set(false);
            }
            PolicyAction::HideScreensaver => self
                .screensaver_commands
                .emit(ScreensaverCommand::Hide(hide_reason)),
            PolicyAction::Suspend => {
                let action = hypertk::untracked(|| {
                    self.settings
                        .suspend_action(self.on_battery.get_untracked())
                });
                log::info!("idle: suspend ({})", action.nick());
                runtime.system.suspend(action);
            }
            PolicyAction::RearmAll => self.rearm(),
            PolicyAction::IdleHint(idle) => runtime.system.set_idle_hint(idle),
        }
    }

    /// Drops every stage watch and makes the ones the timeline arms, each counting from now.
    fn rearm(&self) {
        let runtime = &self.runtime;
        let old = std::mem::take(&mut *runtime.watches.borrow_mut());
        drop(old);
        if !runtime.started.get() {
            return;
        }
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let armed = runtime
            .timeline
            .borrow()
            .armed(&self.timeouts.get_untracked());
        let honor = self.settings.honor_inhibitors.get_untracked();
        let unit = runtime.unit.get();
        let mut watches = Vec::new();
        for (stage, seconds) in armed {
            match source.watch(unit * seconds, honor) {
                Ok(watch) => {
                    let weak = runtime.this.clone();
                    let subscription = watch.on_change(move |&idle| {
                        if let Some(policy) = weak.upgrade() {
                            policy.input(if idle {
                                PolicyInput::StageIdle(stage)
                            } else {
                                PolicyInput::Active
                            });
                        }
                    });
                    watches.push(StageWatch {
                        stage,
                        seconds,
                        _watch: watch,
                        _subscription: subscription,
                    });
                }
                Err(error) => log::warn!("idle: the {} stage: {error}", stage.name()),
            }
        }
        *runtime.watches.borrow_mut() = watches;
    }

    /// The members that mirror the timeline, and the wake watch while the displays are off.
    fn sync_state(&self) {
        let runtime = &self.runtime;
        let (dimmed, displays_off) = {
            let timeline = runtime.timeline.borrow();
            (timeline.dimmed(), timeline.displays_off())
        };
        runtime.dimmed.set(dimmed);
        runtime.displays_off.set(displays_off);
        if !displays_off || !runtime.started.get() {
            let wake = runtime.wake.borrow_mut().take();
            drop(wake);
            return;
        }
        if runtime.wake.borrow().is_some() {
            return;
        }
        let Some(source) = self.source.as_ref() else {
            return;
        };
        // Input only where the compositor has it (an inhibitor must not keep the displays off), else honouring.
        let honor = !source.supports_input_only();
        match source.watch(runtime.unit.get() * WAKE_SECONDS, honor) {
            Ok(watch) => {
                let weak = runtime.this.clone();
                let subscription = watch.on_change(move |&idle| {
                    if !idle && let Some(policy) = weak.upgrade() {
                        policy.input(PolicyInput::Wake);
                    }
                });
                *runtime.wake.borrow_mut() = Some((watch, subscription));
            }
            Err(error) => log::warn!("idle: the wake watch: {error}"),
        }
    }
}

impl Drop for IdlePolicy {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The `Idle` module: starts the policy and registers its IPC target; closing stops it.
pub struct IdleModule {
    policy: Rc<IdlePolicy>,
    #[allow(
        dead_code,
        reason = "held so that the target stays registered while the module lives"
    )]
    ipc: Option<IpcHandler>,
}

impl IdleModule {
    /// `shell.idle_policy()`, started; the target `idle` on `shell.ipc` when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<IdleModule>, hypertk::Error> {
        let policy = shell.idle_policy();
        policy.start();
        let ipc = shell.ipc.as_ref().map(|server| policy.register_ipc(server));
        Ok(Rc::new(IdleModule { policy, ipc }))
    }
}

impl Module for IdleModule {
    fn close(&self) {
        self.policy.stop();
    }
}

#[cfg(test)]
mod tests;
