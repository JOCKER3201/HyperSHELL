// Ported from hyper-shell (Apache-2.0):
//   Core/NightLight.qml
// See LICENSES/Apache-2.0.txt.
//
// Night Light (SystemUI's NightDisplayTile): the screen tinted amber. The settings are the keys `night-light` (whether
// it is on, kept as Android keeps Secure.NIGHT_DISPLAY_ACTIVATED and DMS SessionData.nightModeEnabled, so a restart or
// a new session brings it back), `night-light-temperature` and the schedule (`night-light-schedule`, none or custom
// times, with `night-light-start` and `night-light-end`). Gamma acts only on the compositor the shell runs in, so the
// dry run does not hold it back.
//
// PORT: native (docs/SHELL.md, "Native replacements"): in place of wlsunset, the shell sets the outputs' gamma ramps
// itself (hypertk-svc-wayland's `GammaManager`, `GammaRamp::from_temperature`, gamma 1.0) on every screen while the low
// temperature applies (the schedule's night, or always without one), identity ramps (6500 K, wlsunset's day)
// otherwise; where an output refuses gamma control (`GammaState::Failed`) it uses the CTM (`Ctm::from_temperature`,
// committed per output) instead; `available` is true when the compositor offers either protocol. A change of the
// temperature, the schedule or the time of day's side of the schedule reaches the compositor 300 ms after the changes
// stop (`restartTimer`). `enabled` is "the tint is being applied" (wlsunset running in the QML). Turned off, the gamma
// controls are dropped (the compositor restores the ramps) and the CTMs set back to identity. When no output takes the
// tint at all, the light is turned off and saved so, as the QML does when wlsunset quits by itself. The CTM manager is
// bound only once an output needs it (Hyprland lets only the first client that binds it set CTMs). The PidFile named
// "wlsunset" stays: it ends a wlsunset an earlier QML shell left running, which would hold the outputs' gamma
// (Hyprland gives gamma control to one client per output), and is `ready` before the shell takes the gamma. With
// `HYPER_SHELL_SUNSET` set, the QML's path: that program is run with `nightLight.sunsetCommand` (restarted on changes,
// its pid in the PidFile, its exit handled as the QML does); `sunsetFound` is `command -v` of it, answered at once.
// A headless context (no compositor, no stand-in) makes no PidFile: there is no gamma an earlier wlsunset could hold.
//
// Owner: p2-tiles-display.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::night_light::{self as night, Schedule, Settings as NightSettings};
use hypertk::core::EventLoop;
use hypertk::protocols::GlobalList;
use hypertk::wayland_client::{Connection, Proxy};
use hypertk::{Memo, Prop, Subscription, Timer, batch};
use hypertk_svc_desktop::{Process, ProcessBuilder, StdioMode};
use hypertk_svc_wayland::{Ctm, CtmControl, GammaControl, GammaManager, GammaRamp, GammaState};
use serde_json::json;

use crate::context::Shell;
use crate::core::pid_file::PidFile;
use crate::core::settings::Settings;
use crate::services::clock::SystemClock;

/// The program the QML runs and whose leftover the PidFile ends.
const WLSUNSET: &str = "wlsunset";

/// `restartTimer.interval`.
const RESTART_DELAY: Duration = Duration::from_millis(300);

/// The custom schedule's clock tick.
const MINUTE_TICK: Duration = Duration::from_secs(30);

/// The protocols' interface names (`available` without binding them).
const GAMMA_INTERFACE: &str = "zwlr_gamma_control_manager_v1";
const CTM_INTERFACE: &str = "hyprland_ctm_control_manager_v1";

/// An output the tint goes to: its name and its `wl_output` proxy.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputRef {
    pub name: String,
    pub proxy: Proxy,
}

/// Night Light (SystemUI's NightDisplayTile): the screen tinted amber.
pub struct NightLight {
    /// `sunsetProgram`: `HYPER_SHELL_SUNSET` (the stand-in path), else `None` (native gamma).
    #[allow(dead_code, reason = "the stub's public member; read by the unit tests")]
    pub sunset_program: Option<String>,
    /// `available`: the compositor offers gamma or CTM control (or the stand-in program exists).
    pub available: Memo<bool>,
    /// `settings`: `nightLight.normalizeSettings` of the five keys.
    pub settings: Memo<NightSettings>,
    /// `temperature`.
    pub temperature: Memo<f64>,
    /// `schedule`: "manual" or "custom".
    pub schedule: Memo<String>,
    /// `wanted`: the master switch as saved.
    pub wanted: Memo<bool>,
    /// `enabled`: the tint is applied (the QML's `sunset.running`).
    pub enabled: Prop<bool>,
    /// `night`: the low temperature applies now.
    pub night: Memo<bool>,
    /// `minuteOfDay`: the time of day for a custom schedule, every 30 s while it is custom.
    pub minute_of_day: Prop<u32>,
    keys: Rc<Settings>,
    /// `pidFile`; none without a compositor (a headless context has no gamma an earlier wlsunset could hold).
    pid_file: Option<Rc<PidFile>>,
    /// `commandText`: wlsunset's command line as text (a change of what it says restarts the tint).
    command_text: Memo<String>,
    backend: Backend,
    restart_timer: Timer,
    minute_timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<NightLight>,
}

/// Where the tint comes from.
enum Backend {
    /// The compositor's gamma and CTM protocols.
    Native(Native),
    /// `HYPER_SHELL_SUNSET`: the QML's program path.
    StandIn(StandIn),
    /// No compositor (a headless context): nothing to tint.
    None,
}

/// The QML's `Process` running the stand-in.
struct StandIn {
    program: String,
    /// `sunsetFound`.
    found: Prop<bool>,
    /// `sunset.running`.
    running: Prop<bool>,
    /// `sunset.restarting`.
    restarting: Cell<bool>,
    process: RefCell<Option<Process>>,
}

/// The native tint: gamma ramps per output, the CTM where gamma fails.
struct Native {
    conn: Connection,
    globals: Rc<GlobalList>,
    gamma: Option<GammaManager>,
    /// Bound on first need.
    ctm: RefCell<Option<CtmControl>>,
    outputs: Memo<Vec<OutputRef>>,
    /// The outputs being tinted, by name.
    tinted: RefCell<BTreeMap<String, Tinted>>,
    /// Tinting (the QML's `running`).
    active: Cell<bool>,
}

/// What one output is given.
struct Tinted {
    proxy: Proxy,
    control: Option<GammaControl>,
    _state: Option<hypertk_svc_wayland::Subscription>,
    mode: Mode,
    /// The temperature last sent, with the mode it went by.
    sent: Option<(Mode, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Waiting for the gamma size.
    Pending,
    Gamma,
    Ctm,
    /// Neither protocol takes it.
    Failed,
}

impl NightLight {
    /// The singleton (`ShellContext::night_light`).
    pub fn new(shell: &Shell) -> Rc<NightLight> {
        let backend = match (&shell.hooks.sunset, &shell.app) {
            (Some(program), _) => Backend::StandIn(StandIn {
                program: program.clone(),
                found: Prop::new(hypertk_svc_desktop::files::find_program(program).is_some()),
                running: Prop::new(false),
                restarting: Cell::new(false),
                process: RefCell::new(None),
            }),
            (None, Some(app)) => {
                let outputs = match &shell.screens {
                    Some(screens) => {
                        let model = screens.model();
                        Memo::new(move || {
                            model
                                .rows()
                                .iter()
                                .filter_map(|screen| {
                                    let proxy = screen.wl_output()?.proxy()?;
                                    Some(OutputRef {
                                        name: screen.name(),
                                        proxy,
                                    })
                                })
                                .collect()
                        })
                    }
                    None => Prop::new(Vec::new()).read_only(),
                };
                Backend::Native(Native::new(app.connection(), app.globals(), outputs))
            }
            (None, None) => Backend::None,
        };
        NightLight::with_backend(shell, backend)
    }

    /// The native path on a given connection and outputs (tests: a fake compositor).
    #[cfg(test)]
    pub(crate) fn with_outputs(
        shell: &Shell,
        conn: Connection,
        globals: Rc<GlobalList>,
        outputs: Memo<Vec<OutputRef>>,
    ) -> Rc<NightLight> {
        NightLight::with_backend(shell, Backend::Native(Native::new(conn, globals, outputs)))
    }

    fn with_backend(shell: &Shell, backend: Backend) -> Rc<NightLight> {
        let keys = shell.settings.clone();
        let settings = {
            let keys = keys.clone();
            Memo::new(move || {
                night::normalize_settings(Some(&json!({
                    "on": keys.night_light.get(),
                    "temperature": keys.night_light_temperature.get(),
                    "schedule": keys.night_light_schedule.get(),
                    "start": keys.night_light_start.get(),
                    "end": keys.night_light_end.get(),
                })))
            })
        };
        let temperature = {
            let settings = settings.clone();
            Memo::new(move || settings.with(|value| value.temperature))
        };
        let schedule = {
            let settings = settings.clone();
            Memo::new(move || settings.with(|value| value.schedule.name().to_owned()))
        };
        let wanted = {
            let settings = settings.clone();
            Memo::new(move || settings.with(|value| value.on))
        };
        let minute_of_day = Prop::new(0_u32);
        let night = {
            let (settings, minute_of_day) = (settings.clone(), minute_of_day.clone());
            Memo::new(move || {
                settings.with(|value| match value.schedule {
                    Schedule::Manual => true,
                    Schedule::Custom => {
                        night::in_window(&value.start, &value.end, f64::from(minute_of_day.get()))
                    }
                })
            })
        };
        let sunset_program = match &backend {
            Backend::StandIn(stand_in) => Some(stand_in.program.clone()),
            _ => None,
        };
        let program = sunset_program
            .clone()
            .unwrap_or_else(|| WLSUNSET.to_owned());
        let command_text = {
            let (settings, program) = (settings.clone(), program.clone());
            Memo::new(move || {
                let value = settings.get();
                let saved = json!({
                    "on": value.on,
                    "temperature": value.temperature,
                    "schedule": value.schedule.name(),
                    "start": value.start,
                    "end": value.end,
                });
                serde_json::to_string(&night::sunset_command(&program, Some(&saved)))
                    .unwrap_or_default()
            })
        };
        let available = match &backend {
            Backend::StandIn(stand_in) => stand_in.found.read_only(),
            Backend::Native(native) => {
                let offered = native.globals.find(GAMMA_INTERFACE).is_some()
                    || native.globals.find(CTM_INTERFACE).is_some();
                Prop::new(offered).read_only()
            }
            Backend::None => Prop::new(false).read_only(),
        };
        let pid_file = (!matches!(backend, Backend::None))
            .then(|| PidFile::new(shell, WLSUNSET, &program, "TERM"));
        let restart_timer = Timer::with_interval(RESTART_DELAY);
        let minute_timer = Timer::with_interval(MINUTE_TICK);
        minute_timer.repeat.set(true);
        minute_timer.triggered_on_start.set(true);

        let this = Rc::new_cyclic(|this: &Weak<NightLight>| NightLight {
            sunset_program,
            available,
            settings,
            temperature,
            schedule,
            wanted,
            enabled: Prop::new(false),
            night,
            minute_of_day,
            keys,
            pid_file,
            command_text,
            backend,
            restart_timer,
            minute_timer,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        this.connect();
        this
    }

    /// The QML's handlers and timers.
    fn connect(self: &Rc<Self>) {
        let mut subscriptions = Vec::new();
        let on_self = |f: fn(&NightLight)| {
            let weak = self.this.clone();
            move || {
                if let Some(this) = weak.upgrade() {
                    f(&this);
                }
            }
        };
        // `onCommandTextChanged`: once the changes stop, the tint is set again. The native path also waits so for the
        // night's start and end (wlsunset changes the temperature at those times itself).
        {
            let restart = on_self(NightLight::restart_soon);
            subscriptions.push(self.command_text.on_change(move |_| restart()));
        }
        if matches!(self.backend, Backend::Native(_)) {
            let restart = on_self(NightLight::restart_soon);
            subscriptions.push(self.night.on_change(move |_| restart()));
        }
        // `onWantedChanged`, `onSunsetFoundChanged`, `Settings.onReadyChanged`, `pidFile.onReadyChanged`.
        {
            let update = on_self(NightLight::update_tint);
            subscriptions.push(self.wanted.on_change(move |_| update()));
        }
        {
            let update = on_self(NightLight::update_tint);
            subscriptions.push(self.available.on_change(move |_| update()));
        }
        {
            let update = on_self(NightLight::update_tint);
            subscriptions.push(self.keys.ready.on_change(move |_| update()));
        }
        {
            let update = on_self(NightLight::update_tint);
            if let Some(pid_file) = &self.pid_file {
                subscriptions.push(pid_file.ready.on_change(move |_| update()));
            }
        }
        {
            let restart = on_self(NightLight::restart);
            subscriptions.push(self.restart_timer.triggered.connect(move |_| restart()));
        }
        if let Backend::Native(native) = &self.backend {
            // A screen that comes or goes while the light is on.
            let weak = self.this.clone();
            subscriptions.push(native.outputs.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply_native();
                }
            }));
        }
        // The time of day, for a custom schedule's phase.
        {
            let schedule = self.schedule.clone();
            self.minute_timer
                .running
                .bind(move || schedule.with(|schedule| schedule == "custom"));
            let minute_of_day = self.minute_of_day.clone();
            subscriptions.push(self.minute_timer.triggered.connect(move |_| {
                let now = SystemClock::local_time(crate::core::now_ms());
                minute_of_day.set(now.hour * 60 + now.minute);
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        self.update_tint();
    }

    /// `update(changes)`: the settings with some values changed, written to their keys (`night-light`,
    /// `night-light-temperature`, `night-light-schedule`, `night-light-start`, `night-light-end`).
    pub fn update(&self, change: &dyn Fn(&mut NightSettings)) {
        let mut value = self.settings.get_untracked();
        change(&mut value);
        let temperature = night::clamp_temperature(&json!(value.temperature));
        // One assignment of `Settings.nightLight` in the QML: the five keys change together.
        batch(|| {
            self.keys.night_light.set(value.on);
            self.keys.night_light_temperature.set(temperature as u32);
            self.keys
                .night_light_schedule
                .set(value.schedule.name().to_owned());
            self.keys.night_light_start.set(value.start.clone());
            self.keys.night_light_end.set(value.end.clone());
        });
    }

    /// `setEnabled(on)`.
    pub fn set_enabled(&self, on: bool) {
        if on != self.settings.get_untracked().on {
            self.update(&|value| value.on = on);
        }
    }

    /// `toggle()`.
    pub fn toggle(&self) {
        self.set_enabled(!self.enabled.get_untracked());
    }

    /// `if (sunset.running) restartTimer.restart()`.
    fn restart_soon(&self) {
        let running = match &self.backend {
            Backend::StandIn(stand_in) => stand_in.running.get_untracked(),
            Backend::Native(native) => native.active.get(),
            Backend::None => false,
        };
        if running {
            self.restart_timer.restart();
        }
    }

    /// `sunset.update()`: the tint on while wanted, offered, with the settings read and an earlier wlsunset ended.
    fn update_tint(&self) {
        let want = self.wanted.get_untracked()
            && self.available.get_untracked()
            && self.keys.ready.get_untracked()
            && self
                .pid_file
                .as_ref()
                .is_none_or(|pid_file| pid_file.ready.get_untracked());
        match &self.backend {
            Backend::StandIn(stand_in) => {
                let running = stand_in.running.get_untracked();
                if want && !running && !stand_in.restarting.get() {
                    self.start_stand_in();
                } else if !want && running {
                    self.restart_timer.stop();
                    stand_in.terminate();
                }
            }
            Backend::Native(native) => {
                if want && !native.active.get() {
                    native.active.set(true);
                    self.apply_native();
                } else if !want && native.active.get() {
                    self.restart_timer.stop();
                    native.release();
                    self.enabled.set(false);
                }
            }
            Backend::None => {}
        }
    }

    /// `sunset.restart()`: the stand-in ended and started again; the native ramps sent again.
    fn restart(&self) {
        match &self.backend {
            Backend::StandIn(stand_in) => {
                if !stand_in.running.get_untracked() {
                    return;
                }
                stand_in.restarting.set(true);
                stand_in.terminate();
            }
            Backend::Native(_) => self.apply_native(),
            Backend::None => {}
        }
    }

    /// The temperature the outputs get now: the night's inside the schedule, wlsunset's day (6500 K) outside it.
    fn kelvin(&self) -> u32 {
        if self.night.get_untracked() {
            self.temperature.get_untracked() as u32
        } else {
            night::NEUTRAL_TEMPERATURE as u32
        }
    }

    /// Native: every output given the temperature (new outputs get a gamma control, gone ones are dropped).
    fn apply_native(&self) {
        let Backend::Native(native) = &self.backend else {
            return;
        };
        if !native.active.get() {
            return;
        }
        let outputs = native.outputs.get_untracked();
        {
            let mut tinted = native.tinted.borrow_mut();
            tinted.retain(|name, entry| {
                outputs
                    .iter()
                    .any(|output| output.name == *name && output.proxy == entry.proxy)
            });
        }
        for output in &outputs {
            let known = native.tinted.borrow().contains_key(&output.name);
            if !known {
                let entry = self.tint_entry(native, output);
                native
                    .tinted
                    .borrow_mut()
                    .insert(output.name.clone(), entry);
            }
        }
        let kelvin = self.kelvin();
        let mut ctm_changed = false;
        for output in &outputs {
            ctm_changed |= self.apply_output(native, &output.name, kelvin);
        }
        if ctm_changed && let Some(ctm) = native.ctm.borrow().as_ref() {
            ctm.commit();
        }
        self.update_enabled(native);
    }

    /// A new output's entry: a gamma control whose state changes reach `apply_output`.
    fn tint_entry(&self, native: &Native, output: &OutputRef) -> Tinted {
        let Some(gamma) = &native.gamma else {
            return Tinted {
                proxy: output.proxy.clone(),
                control: None,
                _state: None,
                mode: Mode::Pending,
                sent: None,
            };
        };
        let control = gamma.control(&output.proxy);
        let subscription = {
            let (weak, name) = (self.this.clone(), output.name.clone());
            control.subscribe(move |_state| {
                let Some(this) = weak.upgrade() else {
                    return;
                };
                let Backend::Native(native) = &this.backend else {
                    return;
                };
                if !native.active.get() {
                    return;
                }
                if this.apply_output(native, &name, this.kelvin())
                    && let Some(ctm) = native.ctm.borrow().as_ref()
                {
                    ctm.commit();
                }
                this.update_enabled(native);
            })
        };
        Tinted {
            proxy: output.proxy.clone(),
            control: Some(control),
            _state: Some(subscription),
            mode: Mode::Pending,
            sent: None,
        }
    }

    /// Sends `kelvin` to one output by gamma, or by the CTM where gamma failed; true when a CTM was stored (to be
    /// committed).
    fn apply_output(&self, native: &Native, name: &str, kelvin: u32) -> bool {
        let (proxy, state, mode, sent) = {
            let tinted = native.tinted.borrow();
            let Some(entry) = tinted.get(name) else {
                return false;
            };
            (
                entry.proxy.clone(),
                entry.control.as_ref().map(GammaControl::state),
                entry.mode,
                entry.sent,
            )
        };
        let (new_mode, ctm_stored) = match state {
            Some(GammaState::Pending) => (Mode::Pending, false),
            Some(GammaState::Ready { size }) => {
                if sent == Some((Mode::Gamma, kelvin)) {
                    (Mode::Gamma, false)
                } else {
                    let ramp = GammaRamp::from_temperature(size, kelvin, 1.0);
                    let set =
                        native.tinted.borrow().get(name).and_then(|entry| {
                            entry.control.as_ref().map(|control| control.set(&ramp))
                        });
                    match set {
                        Some(Ok(())) => {
                            self.mark_sent(native, name, Mode::Gamma, kelvin);
                            (Mode::Gamma, false)
                        }
                        Some(Err(error)) => {
                            log::warn!("night light: {name}: {error}");
                            (Mode::Failed, false)
                        }
                        None => (Mode::Pending, false),
                    }
                }
            }
            // `failed`, or no gamma manager at all: the CTM.
            Some(GammaState::Failed) | None => {
                if mode != Mode::Ctm && mode != Mode::Failed {
                    log::info!("night light: {name}: gamma control failed, using the CTM");
                }
                if sent == Some((Mode::Ctm, kelvin)) {
                    (Mode::Ctm, false)
                } else {
                    match native.ctm() {
                        Some(ctm) => match ctm.set(&proxy, Ctm::from_temperature(kelvin)) {
                            Ok(()) => {
                                self.mark_sent(native, name, Mode::Ctm, kelvin);
                                (Mode::Ctm, true)
                            }
                            Err(error) => {
                                if mode != Mode::Failed {
                                    log::warn!("night light: {error}");
                                }
                                (Mode::Failed, false)
                            }
                        },
                        None => {
                            if mode != Mode::Failed {
                                log::warn!(
                                    "night light: {name}: the compositor offers no CTM control either"
                                );
                            }
                            (Mode::Failed, false)
                        }
                    }
                }
            }
        };
        if let Some(entry) = native.tinted.borrow_mut().get_mut(name) {
            entry.mode = new_mode;
        }
        ctm_stored
    }

    fn mark_sent(&self, native: &Native, name: &str, mode: Mode, kelvin: u32) {
        if let Some(entry) = native.tinted.borrow_mut().get_mut(name) {
            entry.sent = Some((mode, kelvin));
        }
    }

    /// `enabled` (the tint applied), and wlsunset's quitting by itself where no output takes the tint at all: the
    /// light is off then, and saved so.
    fn update_enabled(&self, native: &Native) {
        let all_failed = {
            let tinted = native.tinted.borrow();
            !tinted.is_empty() && tinted.values().all(|entry| entry.mode == Mode::Failed)
        };
        self.enabled.set(native.active.get() && !all_failed);
        if native.active.get() && all_failed {
            log::warn!("night light: no output takes the tint (neither gamma nor CTM control)");
            let weak = self.this.clone();
            let turn_off = move || {
                if let Some(this) = weak.upgrade() {
                    this.update(&|value| value.on = false);
                }
            };
            match EventLoop::current() {
                Some(event_loop) => event_loop.add_idle(turn_off).detach(),
                None => turn_off(),
            }
        }
    }

    /// Starts the stand-in with `commandText` (`sunset.update()`'s start).
    fn start_stand_in(&self) {
        let Backend::StandIn(stand_in) = &self.backend else {
            return;
        };
        let Some(event_loop) = EventLoop::current() else {
            log::warn!("night light: no event loop to run {} on", stand_in.program);
            return;
        };
        let argv: Vec<String> =
            serde_json::from_str(&self.command_text.get_untracked()).unwrap_or_default();
        let mut builder = ProcessBuilder::new(argv);
        builder.stdout = StdioMode::Null;
        builder.stderr = StdioMode::Pipe;
        builder.collect = true;
        let process = match Process::spawn(&event_loop, builder) {
            Ok(process) => process,
            Err(error) => {
                log::warn!("night light: {}: {error}", stand_in.program);
                return;
            }
        };
        let pid = process.pid();
        {
            let weak = self.this.clone();
            process.on_exit(move |output| {
                if let Some(this) = weak.upgrade() {
                    let code = match (output.exit.code, output.exit.signal) {
                        (Some(code), _) => code,
                        (None, Some(signal)) => 128 + signal,
                        (None, None) => -1,
                    };
                    let said = String::from_utf8_lossy(&output.stderr).into_owned();
                    let weak = this.this.clone();
                    // After the handle's own callback: the handle is dropped there.
                    let finish = move || {
                        if let Some(this) = weak.upgrade() {
                            this.stand_in_exited(code, &said);
                        }
                    };
                    match EventLoop::current() {
                        Some(event_loop) => event_loop.add_idle(finish).detach(),
                        None => finish(),
                    }
                }
            });
        }
        *stand_in.process.borrow_mut() = Some(process);
        stand_in.running.set(true);
        self.enabled.set(true);
        if let Some(pid_file) = &self.pid_file {
            pid_file.pid.set(pid);
        }
    }

    /// The stand-in's exit: `onExited`, the stderr collector, then `onRunningChanged` and `onProcessIdChanged`.
    fn stand_in_exited(&self, code: i32, said: &str) {
        let Backend::StandIn(stand_in) = &self.backend else {
            return;
        };
        drop(stand_in.process.borrow_mut().take());
        // Quit by itself (not stopped here): the light is off, and saved so.
        if !stand_in.restarting.get() && self.wanted.get_untracked() && code != 0 {
            log::warn!("night light: {} quit ({code})", stand_in.program);
            self.update(&|value| value.on = false);
        }
        let said = said.trim();
        if !said.is_empty() {
            log::warn!("night light: {}: {said}", stand_in.program);
        }
        stand_in.running.set(false);
        self.enabled.set(false);
        if let Some(pid_file) = &self.pid_file {
            pid_file.pid.set(0);
        }
        if stand_in.restarting.get() {
            stand_in.restarting.set(false);
            self.update_tint();
        }
    }
}

impl StandIn {
    /// `running = false`: SIGTERM; the exit follows on the loop.
    fn terminate(&self) {
        if let Some(process) = self.process.borrow().as_ref()
            && let Err(error) = process.kill(hypertk::core::Signal::Term)
        {
            log::warn!("night light: {}: {error}", self.program);
        }
    }
}

impl Native {
    fn new(conn: Connection, globals: Rc<GlobalList>, outputs: Memo<Vec<OutputRef>>) -> Native {
        let gamma = if globals.find(GAMMA_INTERFACE).is_some() {
            match GammaManager::new(&conn, &globals) {
                Ok(gamma) => Some(gamma),
                Err(error) => {
                    log::warn!("night light: {error}");
                    None
                }
            }
        } else {
            None
        };
        Native {
            conn,
            globals,
            gamma,
            ctm: RefCell::new(None),
            outputs,
            tinted: RefCell::new(BTreeMap::new()),
            active: Cell::new(false),
        }
    }

    /// The CTM manager, bound the first time it is needed; `None` when the compositor has none.
    fn ctm(&self) -> Option<CtmControl> {
        if self.ctm.borrow().is_none() && self.globals.find(CTM_INTERFACE).is_some() {
            match CtmControl::new(&self.conn, &self.globals) {
                Ok(ctm) => *self.ctm.borrow_mut() = Some(ctm),
                Err(error) => log::warn!("night light: {error}"),
            }
        }
        self.ctm.borrow().clone()
    }

    /// Off: the gamma controls dropped (the compositor restores the ramps), the CTMs set back to identity.
    fn release(&self) {
        self.active.set(false);
        let entries = std::mem::take(&mut *self.tinted.borrow_mut());
        let ctm = self.ctm.borrow().clone();
        let mut reset = false;
        for entry in entries.values() {
            if entry.mode == Mode::Ctm
                && let Some(ctm) = &ctm
            {
                ctm.reset(&entry.proxy);
                reset = true;
            }
        }
        if reset && let Some(ctm) = &ctm {
            ctm.commit();
        }
        drop(entries);
    }
}

#[cfg(test)]
pub(crate) mod fake_compositor;

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
