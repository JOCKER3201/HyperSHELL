// Ported from mpvbackground 0.0.1 (MIT):
//   crates/daemon/src/app.rs (the screensaver: handle_input, idle_event, rearm_idle, the fullscreen hold-back, the
//   notices' shifts, the gamepad input, handle_request, reload, show, hide)
// See LICENSES/MIT-mpvbackground.txt.
//
// PORT: a module of the shell instead of a daemon (docs/SHELL-P5.md, "The screensaver"): the requests are the IPC
// target `screensaver` instead of mpvbackground's socket; the idle timeout comes from the idle policy (`screensaver-ac`,
// `screensaver-battery`, 0 while an explicit inhibitor holds or the lock screen is up); the idle timer and the
// dismiss watch are watches of the policy's idle source; the fullscreen hold-back follows `FullscreenOutputs`; gamepad
// activity comes through the policy; settings changes are `Input::Reload` at once. A change of the idle timeout while
// it is shown waits for the next re-arm instead of a `Reload` (which would restart the video for nothing: the dismiss
// watch does not depend on it; docs/SHELL-P5.md section 9).
//
// Owner: p5-screensaver.

pub mod activity;
pub mod dismissal;
pub mod settings;
pub mod status;
pub mod window;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use hypertk::{IpcHandler, IpcServer, IpcType, IpcValue, Memo, Prop, Subscription};

use self::activity::{Action, Activity, Input};
use self::dismissal::{
    Request, may_be_the_toggle_keybind, refusal_while_off, toggle_just_dismissed,
};
use self::settings::{ScreensaverSettings, ScreensaverValues};
use self::status::{ScreensaverFacts, status_value};
use self::window::{ScreensaverWindow, Shows, SurfaceEvent};
use crate::context::{Shell, ShellContext};
use crate::idle::source::{IdleSource, IdleWatch};
use crate::idle::{IdlePolicy, ScreensaverCommand};
use crate::shell::Module;
use crate::wallpaper::video::VideoWallpaper;
use crate::wallpaper::video::fullscreen::FullscreenOutputs;
use crate::wallpaper::video::playback::{
    Content, PlayerRequest, Role, VideoBackend, VideoProbe, failure_notice, surface_log_line,
    wants_hdr_path,
};

/// The IPC target.
pub const IPC_TARGET: &str = "screensaver";

/// What the screensaver is made of (the seams); tests pass fakes.
pub struct ScreensaverParts {
    pub settings: Rc<ScreensaverSettings>,
    /// Its timeout, gamepad activity, commands and `screensaver_shown`.
    pub policy: Rc<IdlePolicy>,
    /// It sets `under_screensaver`; its `fullscreen` is the hold-back's.
    pub wallpaper: Rc<VideoWallpaper>,
    pub fullscreen: Rc<FullscreenOutputs>,
    /// The idle timer's and the dismiss watch's source (`None`: only the commands show it).
    pub source: Option<Rc<dyn IdleSource>>,
    pub backend: Option<Rc<dyn VideoBackend>>,
    /// Make windows (false in headless tests: the contents live in the test's headless windows, see
    /// [`Screensaver::shown_on`]).
    pub windows: bool,
}

/// The screensaver: a context singleton (`ShellContext::screensaver`), started by the `Screensaver` module.
pub struct Screensaver {
    pub settings: Rc<ScreensaverSettings>,
    /// It is shown.
    pub shown: Memo<bool>,
    /// The screens it covers now.
    pub shown_on: Memo<Vec<String>>,
    /// `waiting`, `gated`, `shown`.
    pub state: Memo<&'static str>,
    /// The probe of its video.
    pub probe: Rc<VideoProbe>,
    runtime: Runtime,
}

/// What the screensaver runs on, besides its public members.
struct Runtime {
    shell: Weak<ShellContext>,
    policy: Rc<IdlePolicy>,
    wallpaper: Rc<VideoWallpaper>,
    fullscreen: Rc<FullscreenOutputs>,
    source: Option<Rc<dyn IdleSource>>,
    backend: Option<Rc<dyn VideoBackend>>,
    make_windows: bool,
    /// The settings as one value, tracked (a change is applied as mpvbackground's reload).
    values: Memo<ScreensaverValues>,
    activity: RefCell<Activity>,
    shown: Prop<bool>,
    shown_on: Prop<Vec<String>>,
    state: Prop<&'static str>,
    /// The idle timer, or the dismiss watch while shown.
    watch: RefCell<Option<(IdleWatch, Subscription)>>,
    /// Gated: following `fullscreen` (mpvbackground's fullscreen polling).
    polling: Cell<bool>,
    shown_at: Cell<Option<Instant>>,
    /// When `Resumed` input last hid it; taken by the next toggle.
    last_input_dismissal: Cell<Option<Instant>>,
    /// The windows while shown.
    windows: RefCell<Vec<ShownScreen>>,
    /// What follows the probe while shown.
    shown_subscriptions: RefCell<Vec<Subscription>>,
    /// Inputs that arrived while another one was handled (an action's effect), handled in order after it.
    queue: RefCell<VecDeque<(Input, String)>>,
    busy: Cell<bool>,
    started: Cell<bool>,
    subscriptions: RefCell<Vec<Subscription>>,
    /// How long a second of the timeouts lasts (tests shorten it).
    unit: Cell<Duration>,
    this: Weak<Screensaver>,
}

/// One screen's window while shown, and what follows its player.
struct ShownScreen {
    window: Rc<ScreensaverWindow>,
    _failure: Option<Subscription>,
}

impl Screensaver {
    /// On the client backends: `ScreensaverSettings::open` on the shell's settings source (`screensaver` in
    /// hyper-shell.lua), `shell.idle_policy()`, `shell.video_wallpaper()` and its `fullscreen`, the policy's source,
    /// `backend::current`; headless: in-memory settings, no source, no backend, no windows.
    pub fn new(shell: &Shell) -> Rc<Screensaver> {
        let policy = shell.idle_policy();
        let wallpaper = shell.video_wallpaper();
        let fullscreen = wallpaper.fullscreen.clone();
        if shell.app.is_none() {
            return Screensaver::with_parts(
                shell,
                ScreensaverParts {
                    settings: ScreensaverSettings::in_memory(),
                    policy,
                    wallpaper,
                    fullscreen,
                    source: None,
                    backend: None,
                    windows: false,
                },
            );
        }
        let settings = shell
            .settings
            .source()
            .map_or_else(ScreensaverSettings::in_memory, ScreensaverSettings::open);
        log::debug!(
            "screensaver: the settings are {}",
            if settings.is_bound() {
                "bound to hyper-shell.lua"
            } else {
                "in memory"
            }
        );
        let source = policy.source.clone();
        Screensaver::with_parts(
            shell,
            ScreensaverParts {
                settings,
                policy,
                wallpaper,
                fullscreen,
                source,
                backend: crate::wallpaper::video::backend::current(shell),
                windows: true,
            },
        )
    }

    /// Made of `parts`.
    pub fn with_parts(shell: &Shell, parts: ScreensaverParts) -> Rc<Screensaver> {
        let ScreensaverParts {
            settings,
            policy,
            wallpaper,
            fullscreen,
            source,
            backend,
            windows,
        } = parts;
        let values = {
            let settings = settings.clone();
            Memo::new(move || settings.values())
        };
        let initial = values.get_untracked();
        let mut activity = Activity::new(initial.effective_wait_for_fullscreen());
        activity.set_manual_control(initial.manual_control);
        let shown = Prop::new(false);
        let shown_on = Prop::new(Vec::new());
        let state = Prop::new(activity.state_name());
        let probe = VideoProbe::new(Role::Screensaver, backend.clone());
        Rc::new_cyclic(|this: &Weak<Screensaver>| Screensaver {
            settings,
            shown: shown.read_only(),
            shown_on: shown_on.read_only(),
            state: state.read_only(),
            probe,
            runtime: Runtime {
                shell: Rc::downgrade(shell),
                policy,
                wallpaper,
                fullscreen,
                source,
                backend,
                make_windows: windows,
                values,
                activity: RefCell::new(activity),
                shown,
                shown_on,
                state,
                watch: RefCell::new(None),
                polling: Cell::new(false),
                shown_at: Cell::new(None),
                last_input_dismissal: Cell::new(None),
                windows: RefCell::new(Vec::new()),
                shown_subscriptions: RefCell::new(Vec::new()),
                queue: RefCell::new(VecDeque::new()),
                busy: Cell::new(false),
                started: Cell::new(false),
                subscriptions: RefCell::new(Vec::new()),
                unit: Cell::new(Duration::from_secs(1)),
                this: this.clone(),
            },
        })
    }

    /// Arms the idle timer and follows the settings, the policy and the screens (the `Screensaver` module).
    pub fn start(self: &Rc<Self>) {
        let runtime = &self.runtime;
        if runtime.started.replace(true) {
            return;
        }
        let values = runtime.values.get_untracked();
        {
            let mut activity = runtime.activity.borrow_mut();
            activity.set_wait_for_fullscreen(values.effective_wait_for_fullscreen());
            activity.set_manual_control(values.manual_control);
        }
        self.probe.refresh(values.video.as_deref(), false);
        let weak = runtime.this.clone();
        let mut subscriptions = Vec::new();
        // Settings changes apply at once, as mpvbackground's reload did.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.values.on_change(move |values: &ScreensaverValues| {
                if let Some(screensaver) = weak.upgrade() {
                    screensaver.apply_settings(values, false);
                }
            }));
        }
        // A new timeout counts from now (mpvbackground's reload); while shown the dismiss watch does not depend on it.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.policy.screensaver_timeout.on_change(move |_| {
                if let Some(screensaver) = weak.upgrade()
                    && !screensaver.runtime.activity.borrow().is_shown()
                {
                    screensaver.input(Input::Reload, "the idle timeout changed");
                }
            }));
        }
        // Gamepad activity, while it counts.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.policy.gamepad.connect(move |_| {
                if let Some(screensaver) = weak.upgrade() {
                    let values = screensaver.runtime.values.get_untracked();
                    if values.enabled && values.effective_gamepad_activity() {
                        screensaver.input(Input::Gamepad, "gamepad activity");
                    }
                }
            }));
        }
        // The policy's commands (org.freedesktop.ScreenSaver's SetActive, the displays going off, the lock).
        {
            let weak = weak.clone();
            subscriptions.push(runtime.policy.screensaver_commands.connect(move |command| {
                let Some(screensaver) = weak.upgrade() else {
                    return;
                };
                match command {
                    ScreensaverCommand::Activate => {
                        if screensaver.runtime.values.get_untracked().enabled {
                            screensaver.input(Input::Activate, "SetActive(true)");
                        } else {
                            log::info!(
                                "screensaver: SetActive(true) request refused: the screensaver is turned off in the \
                                 settings"
                            );
                        }
                    }
                    ScreensaverCommand::Hide(reason) => screensaver.input(Input::Deactivate, reason),
                }
            }));
        }
        // Gated: the fullscreen windows instead of mpvbackground's poll.
        {
            let weak = weak.clone();
            subscriptions.push(runtime.fullscreen.outputs.on_change(move |_| {
                if let Some(screensaver) = weak.upgrade()
                    && screensaver.runtime.polling.get()
                {
                    let fullscreen = screensaver.fullscreen_now();
                    if !fullscreen {
                        log::info!("screensaver: the fullscreen window is gone: counting the idle time again");
                    }
                    screensaver.input(Input::Fullscreen(fullscreen), "the fullscreen windows changed");
                }
            }));
        }
        // Screens that appear while shown get a window, screens that go lose theirs.
        if let Some(shell) = runtime.shell.upgrade() {
            let weak = weak.clone();
            subscriptions.push(shell.screen_names.on_change(move |_| {
                if let Some(screensaver) = weak.upgrade()
                    && screensaver.runtime.activity.borrow().is_shown()
                {
                    hypertk::batch(|| screensaver.sync_screens());
                }
            }));
        }
        *runtime.subscriptions.borrow_mut() = subscriptions;
        if values.enabled {
            log::info!(
                "screensaver: ready: idle timeout {}, covering {}",
                match runtime.policy.screensaver_timeout.get_untracked() {
                    0 => "off (it starts only through `run`)".to_owned(),
                    secs => format!("{secs} s"),
                },
                match values.effective_outputs() {
                    [] => "all outputs".to_owned(),
                    outputs => outputs.join(", "),
                }
            );
        } else {
            log::info!("screensaver: ready: the screensaver is turned off in the settings");
        }
        self.rearm();
    }

    /// Hides it and drops the timer (shutdown).
    pub fn stop(&self) {
        let runtime = &self.runtime;
        if !runtime.started.replace(false) {
            return;
        }
        let subscriptions = std::mem::take(&mut *runtime.subscriptions.borrow_mut());
        drop(subscriptions);
        runtime.queue.borrow_mut().clear();
        if runtime.activity.borrow().is_shown() || !runtime.windows.borrow().is_empty() {
            hypertk::batch(|| self.hide("exiting"));
        }
        let values = runtime.values.get_untracked();
        let mut activity = Activity::new(values.effective_wait_for_fullscreen());
        activity.set_manual_control(values.manual_control);
        *runtime.activity.borrow_mut() = activity;
        runtime.polling.set(false);
        let watch = runtime.watch.borrow_mut().take();
        drop(watch);
        self.sync_state();
    }

    /// A request: `ok`, `error: ...`, or for `Status` the JSON text (`ipc::js_json`).
    pub fn handle_request(self: &Rc<Self>, request: Request) -> String {
        let runtime = &self.runtime;
        let values = runtime.values.get_untracked();
        if let Some(refusal) = refusal_while_off(request, values.enabled) {
            log::info!(
                "screensaver: {} request refused: the screensaver is turned off in the settings",
                request.as_str()
            );
            return refusal.to_owned();
        }
        match request {
            Request::Activate => self.input(Input::Activate, "activate request"),
            Request::Deactivate => self.input(Input::Deactivate, "deactivate request"),
            Request::Toggle => {
                let just_dismissed = toggle_just_dismissed(
                    runtime.last_input_dismissal.take(),
                    Instant::now(),
                    values.manual_control,
                );
                if just_dismissed && !runtime.activity.borrow().is_shown() {
                    log::debug!(
                        "screensaver: toggle right after an input dismissal: staying hidden"
                    );
                }
                self.input(Input::Toggle { just_dismissed }, "toggle request");
            }
            Request::Reload => {
                log::info!("screensaver: settings reloaded (reload request)");
                let values = hypertk::untracked(|| self.settings.values());
                self.apply_settings(&values, true);
                runtime.wallpaper.reload();
            }
            Request::Status => return crate::ipc::js_json(&self.status()),
        }
        "ok".to_owned()
    }

    /// `screensaver status` as a value (with the video wallpaper's object).
    pub fn status(&self) -> serde_json::Value {
        let runtime = &self.runtime;
        let values = runtime.values.get_untracked();
        let connected = runtime
            .shell
            .upgrade()
            .map(|shell| shell.screen_names.get_untracked())
            .unwrap_or_default();
        let forced = runtime.activity.borrow().is_forced();
        let notice = match self.probe.content.get_untracked() {
            Content::Notice(notice) => Some(notice.describe()),
            Content::Video(_) => None,
        };
        let facts = ScreensaverFacts {
            enabled: values.enabled,
            state: self.state.get_untracked(),
            forced,
            outputs: connected
                .iter()
                .filter(|name| values.covers(name))
                .cloned()
                .collect(),
            shown_on: self.shown_on.get_untracked(),
            video: values
                .video
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
            video_hdr: self.probe.hdr.get_untracked(),
            notice,
            gamepads: if values.enabled && values.effective_gamepad_activity() {
                runtime.policy.gamepads.get_untracked()
            } else {
                0
            },
            manual_control: values.manual_control,
            idle_timeout_secs: runtime.policy.timeouts.get_untracked().screensaver,
            color_management: runtime
                .backend
                .as_ref()
                .is_some_and(|backend| backend.color_management()),
        };
        status_value(&facts, runtime.wallpaper.status(&connected))
    }

    /// Registers the target `screensaver`: `run()`, `preview()`, `kill()`, `toggle()`, `reload()`, `status()`, each
    /// returning a string.
    pub fn register_ipc(self: &Rc<Self>, server: &IpcServer) -> IpcHandler {
        let handler = IpcHandler::new(server, IPC_TARGET);
        for name in ["run", "preview", "kill", "toggle", "reload", "status"] {
            let Some(request) = Request::from_function(name) else {
                continue;
            };
            let weak = Rc::downgrade(self);
            handler.function(name, &[], IpcType::String, move |_| match weak.upgrade() {
                Some(screensaver) => IpcValue::String(screensaver.handle_request(request)),
                None => IpcValue::Void,
            });
        }
        handler
    }

    /// A screensaver window's surface input (`Input::SurfaceInput`), ignored unless shown and past `INPUT_GRACE`.
    pub(crate) fn surface_event(&self, event: SurfaceEvent) {
        let SurfaceEvent::Input(what) = event;
        let runtime = &self.runtime;
        let in_grace = runtime
            .shown_at
            .get()
            .is_some_and(|at| at.elapsed() < dismissal::INPUT_GRACE);
        if !self.shown.get_untracked() || in_grace {
            return;
        }
        self.input(Input::SurfaceInput, &format!("{what} on the screensaver"));
    }

    /// Makes a second of the timeouts (and the dismiss watch's second) last `unit` (the headless tests' timelines).
    #[cfg(test)]
    pub(crate) fn set_time_unit(&self, unit: Duration) {
        self.runtime.unit.set(unit);
    }

    /// Whether it follows the fullscreen windows now (gated; tests).
    #[cfg(test)]
    pub(crate) fn is_polling(&self) -> bool {
        self.runtime.polling.get()
    }

    /// Whether it has an idle watch now (tests).
    #[cfg(test)]
    pub(crate) fn has_watch(&self) -> bool {
        self.runtime.watch.borrow().is_some()
    }

    /// mpvbackground's reload, from the settings: the activity's flags, the probe (forced by a `reload` request), off
    /// while shown hides first, then `Reload`.
    fn apply_settings(&self, values: &ScreensaverValues, force: bool) {
        let runtime = &self.runtime;
        if !runtime.started.get() {
            return;
        }
        {
            let mut activity = runtime.activity.borrow_mut();
            activity.set_wait_for_fullscreen(values.effective_wait_for_fullscreen());
            activity.set_manual_control(values.manual_control);
        }
        self.probe.refresh(values.video.as_deref(), force);
        if !values.enabled && runtime.activity.borrow().is_shown() {
            self.input(
                Input::Deactivate,
                "the screensaver was turned off in the settings",
            );
        }
        self.input(Input::Reload, "the settings changed");
    }

    /// Whether a covered screen shows a fullscreen window now.
    fn fullscreen_now(&self) -> bool {
        let values = self.runtime.values.get_untracked();
        hypertk::untracked(|| self.runtime.fullscreen.on(values.effective_outputs()))
    }

    /// Handles `input` now, or after the input being handled.
    fn input(&self, input: Input, reason: &str) {
        let runtime = &self.runtime;
        if !runtime.started.get() {
            return;
        }
        runtime
            .queue
            .borrow_mut()
            .push_back((input, reason.to_owned()));
        if runtime.busy.replace(true) {
            return;
        }
        loop {
            let next = runtime.queue.borrow_mut().pop_front();
            let Some((input, reason)) = next else {
                break;
            };
            hypertk::batch(|| self.handle(input, &reason));
        }
        runtime.busy.set(false);
    }

    /// Feeds the state machine and carries out its actions in order (mpvbackground's `handle_input`).
    fn handle(&self, input: Input, reason: &str) {
        let runtime = &self.runtime;
        if !runtime.started.get() {
            return;
        }
        let actions = runtime.activity.borrow_mut().handle(input);
        if may_be_the_toggle_keybind(input) && actions.contains(&Action::Hide) {
            runtime.last_input_dismissal.set(Some(Instant::now()));
        }
        for action in actions {
            match action {
                Action::Show => self.show(reason),
                Action::Hide => self.hide(reason),
                Action::RearmIdle => self.rearm(),
                Action::StartFullscreenPolling => {
                    log::info!(
                        "screensaver: idle, but a fullscreen window is shown on a covered screen: waiting for it to \
                         close"
                    );
                    runtime.polling.set(true);
                }
                Action::StopFullscreenPolling => runtime.polling.set(false),
            }
        }
        self.sync_state();
    }

    /// The memos that mirror the state machine.
    fn sync_state(&self) {
        let runtime = &self.runtime;
        let (name, shown) = {
            let activity = runtime.activity.borrow();
            (activity.state_name(), activity.is_shown())
        };
        runtime.state.set(name);
        runtime.shown.set(shown);
    }

    /// Drops the idle watch and makes the one that fits now (mpvbackground's `rearm_idle`): the dismiss watch while
    /// shown, the timeout otherwise (counted from now), none when the timeout is 0 or the screensaver is off.
    fn rearm(&self) {
        let runtime = &self.runtime;
        let old = runtime.watch.borrow_mut().take();
        drop(old);
        if !runtime.started.get() {
            return;
        }
        let Some(source) = runtime.source.as_ref() else {
            return;
        };
        let shown = runtime.activity.borrow().is_shown();
        let values = runtime.values.get_untracked();
        let timeout = if values.enabled {
            runtime.policy.screensaver_timeout.get_untracked()
        } else {
            0
        };
        let Some(spec) = dismissal::watch(shown, timeout, source.supports_input_only()) else {
            if values.enabled {
                log::debug!("screensaver: idle timer off: it starts only through `run`");
            } else {
                log::debug!("screensaver: turned off: no idle timer");
            }
            return;
        };
        match source.watch(self.scaled(spec.timeout), spec.honor_inhibitors) {
            Ok(watch) => {
                let weak = runtime.this.clone();
                let subscription = watch.on_change(move |&idle| {
                    if let Some(screensaver) = weak.upgrade() {
                        screensaver.idle_event(idle);
                    }
                });
                if shown {
                    log::debug!(
                        "screensaver: dismiss watch armed ({} ms{})",
                        spec.timeout.as_millis(),
                        if spec.honor_inhibitors {
                            ""
                        } else {
                            ", ignores inhibitors"
                        }
                    );
                } else {
                    log::debug!("screensaver: idle timer armed ({timeout} s)");
                }
                *runtime.watch.borrow_mut() = Some((watch, subscription));
            }
            Err(error) => log::warn!("screensaver: the idle watch: {error}"),
        }
    }

    /// The watch turned idle or active (mpvbackground's `idle_event`).
    fn idle_event(&self, idled: bool) {
        let runtime = &self.runtime;
        if idled {
            let values = runtime.values.get_untracked();
            let (shown, waiting) = {
                let activity = runtime.activity.borrow();
                (activity.is_shown(), activity.state_name() == "waiting")
            };
            if !values.enabled && !shown {
                return;
            }
            // Only the waiting state looks at `fullscreen`.
            let fullscreen =
                values.effective_wait_for_fullscreen() && waiting && self.fullscreen_now();
            self.input(Input::Idled { fullscreen }, "idle timeout");
        } else {
            self.input(Input::Resumed, "keyboard or pointer activity");
        }
    }

    /// A duration of the settings in the test's time unit.
    fn scaled(&self, duration: Duration) -> Duration {
        let unit = self.runtime.unit.get();
        if unit == Duration::from_secs(1) {
            duration
        } else {
            duration.mul_f64(unit.as_secs_f64())
        }
    }

    /// The screens it covers among the connected ones.
    fn covered_screens(&self) -> Vec<String> {
        let values = self.runtime.values.get_untracked();
        self.runtime
            .shell
            .upgrade()
            .map(|shell| shell.screen_names.get_untracked())
            .unwrap_or_default()
            .into_iter()
            .filter(|name| values.covers(name))
            .collect()
    }

    /// mpvbackground's `show`: the dismiss watch first (so that even a failure below can be dismissed), the
    /// wallpapers under it pause, a window per covered screen, black until the probe answers.
    fn show(&self, reason: &str) {
        let runtime = &self.runtime;
        log::info!("screensaver: shown ({reason})");
        runtime.shown_at.set(Some(Instant::now()));
        self.rearm();
        let values = runtime.values.get_untracked();
        self.probe.refresh(values.video.as_deref(), false);
        runtime.policy.screensaver_shown.set(true);
        // The windows follow the probe: black while it runs, then the video or the notice.
        let mut subscriptions = Vec::new();
        for memo_change in [
            self.probe.pending.on_change({
                let weak = runtime.this.clone();
                move |_| {
                    if let Some(screensaver) = weak.upgrade() {
                        screensaver.refresh_contents();
                    }
                }
            }),
            self.probe.content.on_change({
                let weak = runtime.this.clone();
                move |_| {
                    if let Some(screensaver) = weak.upgrade() {
                        screensaver.refresh_contents();
                    }
                }
            }),
        ] {
            subscriptions.push(memo_change);
        }
        // The embedded backend can show video only once the compositor's device is there: a screen that showed black
        // because no player could be made gets its player when that changes.
        if let Some(usable) = runtime
            .backend
            .as_ref()
            .and_then(|backend| backend.usable())
        {
            let weak = runtime.this.clone();
            subscriptions.push(usable.on_change(move |usable| {
                if *usable && let Some(screensaver) = weak.upgrade() {
                    screensaver.fill_black_screens();
                }
            }));
        }
        *runtime.shown_subscriptions.borrow_mut() = subscriptions;
        self.sync_screens();
        if self.covered_screens().is_empty() {
            log::warn!(
                "screensaver: no connected output is selected in the settings; nothing is shown"
            );
        }
    }

    /// mpvbackground's `hide`: the windows and their players go, the wallpapers play again.
    fn hide(&self, reason: &str) {
        let runtime = &self.runtime;
        log::info!("screensaver: hidden ({reason})");
        let subscriptions = std::mem::take(&mut *runtime.shown_subscriptions.borrow_mut());
        drop(subscriptions);
        let windows = std::mem::take(&mut *runtime.windows.borrow_mut());
        for screen in windows {
            screen.window.close();
        }
        runtime.shown_at.set(None);
        runtime.shown_on.set(Vec::new());
        runtime.wallpaper.under_screensaver.set(Vec::new());
        runtime.policy.screensaver_shown.set(false);
    }

    /// While shown: a window on every covered screen (none headless), `shown_on` and the wallpaper's
    /// `under_screensaver` with them.
    fn sync_screens(&self) {
        let runtime = &self.runtime;
        let covered = self.covered_screens();
        runtime.wallpaper.under_screensaver.set(covered.clone());
        let shell = runtime.shell.upgrade();
        let windowed =
            runtime.make_windows && shell.as_ref().is_some_and(|shell| shell.app.is_some());
        if !windowed {
            runtime.shown_on.set(covered);
            return;
        }
        let Some(shell) = shell else {
            return;
        };
        let gone: Vec<ShownScreen> = {
            let mut windows = runtime.windows.borrow_mut();
            let (keep, gone) = std::mem::take(&mut *windows)
                .into_iter()
                .partition(|screen| covered.contains(&screen.window.screen));
            *windows = keep;
            gone
        };
        for screen in gone {
            screen.window.close();
        }
        let shown_at = runtime.shown_at.get().unwrap_or_else(Instant::now);
        for name in &covered {
            if runtime
                .windows
                .borrow()
                .iter()
                .any(|screen| &screen.window.screen == name)
            {
                continue;
            }
            let Some(screen) = shell
                .screens
                .as_ref()
                .and_then(|screens| screens.by_name(name))
            else {
                continue;
            };
            let on_event: Rc<dyn Fn(SurfaceEvent)> = {
                let weak = runtime.this.clone();
                Rc::new(move |event| {
                    if let Some(screensaver) = weak.upgrade() {
                        screensaver.surface_event(event);
                    }
                })
            };
            match ScreensaverWindow::new(&shell, &screen, on_event) {
                Ok(window) => {
                    window.content().mark_shown(shown_at);
                    let failure = self.fill(&window);
                    runtime.windows.borrow_mut().push(ShownScreen {
                        window,
                        _failure: failure,
                    });
                }
                Err(error) => log::warn!("screensaver: the window on {name}: {error}"),
            }
        }
        let shown_on = runtime
            .windows
            .borrow()
            .iter()
            .map(|screen| screen.window.screen.clone())
            .collect();
        runtime.shown_on.set(shown_on);
    }

    /// Every window shows what the probe says now.
    fn refresh_contents(&self) {
        let windows: Vec<Rc<ScreensaverWindow>> = self
            .runtime
            .windows
            .borrow()
            .iter()
            .map(|screen| screen.window.clone())
            .collect();
        let mut failures = Vec::new();
        for window in &windows {
            failures.push(self.fill(window));
        }
        for (screen, failure) in self.runtime.windows.borrow_mut().iter_mut().zip(failures) {
            screen._failure = failure;
        }
    }

    /// The windows that show black while the probe has a video (no player could be made) show what the probe says
    /// again: the embedded backend became usable.
    fn fill_black_screens(&self) {
        if self.probe.pending.get_untracked()
            || !matches!(self.probe.content.get_untracked(), Content::Video(_))
        {
            return;
        }
        let windows: Vec<Rc<ScreensaverWindow>> = self
            .runtime
            .windows
            .borrow()
            .iter()
            .map(|screen| screen.window.clone())
            .filter(|window| matches!(window.content().shows(), Shows::Black))
            .collect();
        let mut failures = Vec::new();
        for window in &windows {
            log::info!(
                "screensaver: {}: the video can be shown now; its player is made",
                window.screen
            );
            failures.push((window.screen.clone(), self.fill(window)));
        }
        for screen in self.runtime.windows.borrow_mut().iter_mut() {
            if let Some((_, failure)) = failures
                .iter_mut()
                .find(|(name, _)| *name == screen.window.screen)
            {
                screen._failure = failure.take();
            }
        }
    }

    /// Shows on `window` what the probe says: black while it runs, the notice, else a player (black when none can be
    /// made); a player that gives up switches the window to its notice. Returns what follows the player.
    fn fill(&self, window: &Rc<ScreensaverWindow>) -> Option<Subscription> {
        let (shows, failure) = self.shows_for(&window.screen, window.content());
        log::debug!("screensaver: {} shows {}", window.screen, shows.name());
        window.content().show(shows);
        failure
    }

    /// mpvbackground's `wants_hdr_path` for one of its screens: its HDR settings, the probe's HDR video, the
    /// compositor's colour management and the output's PQ signal.
    pub(crate) fn hdr_path_on(&self, screen: &str) -> bool {
        let runtime = &self.runtime;
        let Some(backend) = runtime.backend.as_ref() else {
            return false;
        };
        wants_hdr_path(
            &runtime.values.get_untracked().hdr,
            self.probe.plays_hdr(),
            backend.color_management(),
            backend.output_is_pq(screen),
        )
    }

    /// What a screen shows now, and what follows its player (mpvbackground's screen contents).
    fn shows_for(
        &self,
        screen: &str,
        content: &Rc<window::ScreensaverContent>,
    ) -> (Shows, Option<Subscription>) {
        let runtime = &self.runtime;
        if self.probe.pending.get_untracked() {
            return (Shows::Black, None);
        }
        let path = match self.probe.content.get_untracked() {
            Content::Notice(notice) => {
                log::info!(
                    "screensaver: {screen}: {}",
                    surface_log_line(&Content::Notice(notice.clone()), false)
                );
                return (Shows::Notice(notice), None);
            }
            Content::Video(path) => path,
        };
        let Some(backend) = runtime.backend.as_ref() else {
            return (Shows::Black, None);
        };
        let request = PlayerRequest {
            path: path.clone(),
            hdr: runtime.values.get_untracked().hdr,
            role: Role::Screensaver,
            screen: screen.to_owned(),
        };
        match backend.player(&request) {
            Ok(player) => {
                // mpvbackground's line names the path the screen asks for when it is made (its output's colour
                // description is known by then; the player's subsurface comes once its item is in the window).
                log::info!(
                    "screensaver: {screen}: {}",
                    surface_log_line(&Content::Video(path.clone()), self.hdr_path_on(screen))
                );
                let failure = player.failure();
                if let Some(failure) = failure.get_untracked() {
                    return (Shows::Notice(failure_notice(&path, &failure)), None);
                }
                let weak = Rc::downgrade(content);
                let subscription = failure.on_change(move |failure| {
                    if let (Some(failure), Some(content)) = (failure, weak.upgrade()) {
                        let notice = failure_notice(&path, failure);
                        log::warn!("screensaver: {}", notice.describe());
                        content.show(Shows::Notice(notice));
                    }
                });
                (Shows::Video(player), Some(subscription))
            }
            Err(error) => {
                log::warn!("screensaver: {screen}: no player: {error}");
                (Shows::Black, None)
            }
        }
    }
}

impl Drop for Screensaver {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The `Screensaver` module: starts the screensaver and registers its IPC target; closing stops it.
pub struct ScreensaverModule {
    screensaver: Rc<Screensaver>,
    #[allow(
        dead_code,
        reason = "held so that the target stays registered while the module lives"
    )]
    ipc: Option<IpcHandler>,
}

impl ScreensaverModule {
    /// `shell.screensaver()`, started; the target on `shell.ipc` when there is one.
    pub fn new(shell: &Shell) -> Result<Rc<ScreensaverModule>, hypertk::Error> {
        let screensaver = shell.screensaver();
        screensaver.start();
        let ipc = shell
            .ipc
            .as_ref()
            .map(|server| screensaver.register_ipc(server));
        Ok(Rc::new(ScreensaverModule { screensaver, ipc }))
    }
}

impl Module for ScreensaverModule {
    fn close(&self) {
        self.screensaver.stop();
    }
}

#[cfg(test)]
mod tests;
