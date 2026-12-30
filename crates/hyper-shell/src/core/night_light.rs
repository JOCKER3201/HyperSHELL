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
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.6). In place of wlsunset the tint is
// `Compositor::set_gamma` per output with a gamma table (`OutputInfo::gamma_size`, the ramp of
// `GammaRamp::from_temperature`, gamma 1.0, converted to the contract's) while the low temperature applies (the
// schedule's night, or always without one), 6500 K (wlsunset's day) otherwise, restored with `set_gamma(output, None)`
// when the light goes off. A change of the temperature or of the time of day's side of the schedule reaches the
// compositor 300 ms after the changes stop (`restartTimer`). `enabled` is "the tint is being applied" (wlsunset running
// in the QML). There is no CTM fallback: the embed contract (1.6) has `set_ctm` only, and the output's one CTM belongs
// to the screen effects. The light is unavailable while no output has a gamma table (the log names each enabled
// output's `gamma_size` then: a headless or nested output has none), and after the host answered
// `NotSupported` (docs/EMBEDDED.md section 6.4); an output the host refuses by another error counts as failed, and the
// light goes off and is saved so when every output fails, as the QML does when wlsunset quits by itself. No program
// holds the gamma inside the compositor, so the QML's PidFile for a leftover wlsunset has no counterpart. Headless (no
// compositor) there is nothing to tint.
//
// Owner: p2-tiles-display; the embedded backend: shell-lock.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};
use std::time::Duration;

use hyper_shell_logic::core::night_light::{self as night, Schedule, Settings as NightSettings};
use hypertk::core::EventLoop;
use hypertk::embedded::contract::color::GammaRamp as EmbeddedRamp;
use hypertk::embedded::contract::output::OutputInfo;
use hypertk::embedded::contract::{Event, HostError, OutputId};
use hypertk::embedded::services::{Change, Compositor};
use hypertk::{Memo, Prop, Subscription, Timer, batch};
use hypertk_svc_wayland::GammaRamp;
use serde_json::json;

use crate::context::Shell;
use crate::core::settings::Settings;
use crate::services::clock::SystemClock;

/// `restartTimer.interval`.
const RESTART_DELAY: Duration = Duration::from_millis(300);

/// The custom schedule's clock tick.
const MINUTE_TICK: Duration = Duration::from_secs(30);

/// Night Light (SystemUI's NightDisplayTile): the screen tinted amber.
pub struct NightLight {
    /// `available`: an output has a gamma table and the host did not refuse gamma as unsupported.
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
    backend: Backend,
    restart_timer: Timer,
    minute_timer: Timer,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<NightLight>,
}

/// Where the tint comes from.
enum Backend {
    /// Inside HyperWM: the compositor's gamma tables through the host.
    Embedded(Embedded),
    /// No compositor (a headless context): nothing to tint.
    None,
}

/// An output of the embedded compositor that has a gamma table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GammaOutput {
    id: OutputId,
    name: String,
    size: u32,
}

/// The embedded tint: gamma ramps through the host.
struct Embedded {
    compositor: Compositor,
    /// The enabled outputs with a gamma table, kept current from the compositor's output events.
    outputs: Prop<Vec<GammaOutput>>,
    /// The host answered `NotSupported`: the light is unavailable.
    unsupported: Prop<bool>,
    /// The outputs being tinted: the temperature each was given (`None`: the host refused it).
    tinted: RefCell<BTreeMap<OutputId, Option<u32>>>,
    /// Tinting (the QML's `running`).
    active: Cell<bool>,
    /// The outputs without a gamma table the log said so about (one line each).
    told: RefCell<BTreeSet<OutputId>>,
    reader: Rc<RefCell<Option<Compositor>>>,
    _subscription: hypertk::core::Subscription,
}

impl Embedded {
    fn new(compositor: Compositor) -> Embedded {
        let outputs = Prop::new(gamma_outputs(&compositor));
        // The last "no output has a gamma table" summary the log gave (said again only when it changes).
        let unavailable_told = Rc::new(RefCell::new(None));
        tell_unavailable(&compositor, &unavailable_told);
        // The subscription reads the outputs again from the service, which owns the subscription: the handle it holds
        // is let go of when this is dropped, which breaks the cycle.
        let reader = Rc::new(RefCell::new(Some(compositor.clone())));
        let subscription = {
            let (outputs, reader, told) =
                (outputs.clone(), reader.clone(), unavailable_told.clone());
            compositor.subscribe(move |change| {
                let refresh = matches!(
                    change,
                    Change::Reset
                        | Change::Event(
                            Event::OutputAdded(_)
                                | Event::OutputRemoved(_)
                                | Event::OutputChanged(_)
                        )
                );
                if refresh && let Some(service) = reader.borrow().as_ref() {
                    outputs.set(gamma_outputs(service));
                    tell_unavailable(service, &told);
                }
            })
        };
        Embedded {
            compositor,
            outputs,
            unsupported: Prop::new(false),
            tinted: RefCell::new(BTreeMap::new()),
            active: Cell::new(false),
            told: RefCell::new(BTreeSet::new()),
            reader,
            _subscription: subscription,
        }
    }
}

impl Embedded {
    /// Off: the ramps given back (the host restores the default ones).
    fn release(&self) {
        self.active.set(false);
        let tinted = std::mem::take(&mut *self.tinted.borrow_mut());
        for (id, sent) in tinted {
            if sent.is_some()
                && let Err(error) = self.compositor.set_gamma(id, None)
            {
                log::debug!("night light: restoring the ramp: {error}");
            }
        }
    }
}

impl Drop for Embedded {
    fn drop(&mut self) {
        self.reader.borrow_mut().take();
    }
}

/// The enabled outputs that have a gamma table, whatever their colour description.
///
/// Deliberately no transfer-function filter: PQ and HLG outputs get the same plain SDR ramp as sRGB ones, because the
/// compositor turns a ramp on such an output into a transfer-aware LUT (the ramp's per-channel white-point gains
/// applied in linear light; HyperWM's `docs/PICTURE.md`). Skipping or pre-distorting HDR outputs here would
/// double-correct them.
fn gamma_outputs(compositor: &Compositor) -> Vec<GammaOutput> {
    compositor
        .outputs()
        .into_iter()
        .filter(|output| output.enabled && output.gamma_size > 0)
        .map(|output| GammaOutput {
            id: output.id,
            name: output.name,
            size: output.gamma_size,
        })
        .collect()
}

/// Why the light is unavailable when no enabled output has a gamma table: every enabled output with its
/// `gamma_size` (`HTK-1 gamma_size 0, HTK-2 gamma_size 0`); `None` while an output has one or no output is enabled.
fn no_gamma_table_summary(outputs: &[OutputInfo]) -> Option<String> {
    let enabled: Vec<&OutputInfo> = outputs.iter().filter(|output| output.enabled).collect();
    if enabled.is_empty() || enabled.iter().any(|output| output.gamma_size > 0) {
        return None;
    }
    Some(
        enabled
            .iter()
            .map(|output| format!("{} gamma_size {}", output.name, output.gamma_size))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// Logs once per change that the light is unavailable because the compositor reports no gamma table on any enabled
/// output (a nested or headless output has none), with each output's `gamma_size` as the evidence.
fn tell_unavailable(compositor: &Compositor, told: &RefCell<Option<String>>) {
    let summary = no_gamma_table_summary(&compositor.outputs());
    if *told.borrow() == summary {
        return;
    }
    if let Some(summary) = &summary {
        log::info!("night light: unavailable: no enabled output has a gamma table ({summary})");
    }
    *told.borrow_mut() = summary;
}

impl NightLight {
    /// The singleton (`ShellContext::night_light`).
    pub fn new(shell: &Shell) -> Rc<NightLight> {
        let embedded = hypertk::embedded::current().map(|context| context.compositor().clone());
        NightLight::with_compositor(shell, embedded)
    }

    /// The tint on a compositor given (`None`: headless, nothing to tint); tests pass one over a recording host.
    pub(crate) fn with_compositor(shell: &Shell, compositor: Option<Compositor>) -> Rc<NightLight> {
        let backend = match compositor {
            Some(compositor) => Backend::Embedded(Embedded::new(compositor)),
            None => Backend::None,
        };
        NightLight::with_backend(shell, backend)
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
        let available = match &backend {
            Backend::Embedded(embedded) => {
                let (outputs, unsupported) =
                    (embedded.outputs.clone(), embedded.unsupported.clone());
                Memo::new(move || !unsupported.get() && outputs.with(|outputs| !outputs.is_empty()))
            }
            Backend::None => Prop::new(false).read_only(),
        };
        let restart_timer = Timer::with_interval(RESTART_DELAY);
        let minute_timer = Timer::with_interval(MINUTE_TICK);
        minute_timer.repeat.set(true);
        minute_timer.triggered_on_start.set(true);

        let this = Rc::new_cyclic(|this: &Weak<NightLight>| NightLight {
            available,
            settings,
            temperature,
            schedule,
            wanted,
            enabled: Prop::new(false),
            night,
            minute_of_day,
            keys,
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
        // `onCommandTextChanged` (a new temperature) and the night's start and end (wlsunset changes the temperature at
        // those times itself): once the changes stop, the tint is set again.
        {
            let restart = on_self(NightLight::restart_soon);
            subscriptions.push(self.temperature.on_change(move |_| restart()));
        }
        {
            let restart = on_self(NightLight::restart_soon);
            subscriptions.push(self.night.on_change(move |_| restart()));
        }
        // `onWantedChanged`, `onSunsetFoundChanged` (here: available), `Settings.onReadyChanged`.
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
            let restart = on_self(NightLight::restart);
            subscriptions.push(self.restart_timer.triggered.connect(move |_| restart()));
        }
        if let Backend::Embedded(embedded) = &self.backend {
            let weak = self.this.clone();
            subscriptions.push(embedded.outputs.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply_embedded();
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
            Backend::Embedded(embedded) => embedded.active.get(),
            Backend::None => false,
        };
        if running {
            self.restart_timer.restart();
        }
    }

    /// `sunset.update()`: the tint on while wanted, offered and with the settings read.
    fn update_tint(&self) {
        let want = self.wanted.get_untracked()
            && self.available.get_untracked()
            && self.keys.ready.get_untracked();
        match &self.backend {
            Backend::Embedded(embedded) => {
                if want && !embedded.active.get() {
                    embedded.active.set(true);
                    self.apply_embedded();
                } else if !want && embedded.active.get() {
                    self.restart_timer.stop();
                    embedded.release();
                    self.enabled.set(false);
                }
            }
            Backend::None => {}
        }
    }

    /// `sunset.restart()`: the ramps sent again.
    fn restart(&self) {
        match &self.backend {
            Backend::Embedded(_) => self.apply_embedded(),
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

    /// Embedded: every output with a gamma table given the temperature, the ramp converted to the contract's; the
    /// light goes off when the host takes it nowhere.
    fn apply_embedded(&self) {
        let Backend::Embedded(embedded) = &self.backend else {
            return;
        };
        if !embedded.active.get() {
            return;
        }
        let outputs = embedded.outputs.get_untracked();
        // An output that went away is let go of; the host restored its ramp with it.
        embedded
            .tinted
            .borrow_mut()
            .retain(|id, _| outputs.iter().any(|output| output.id == *id));
        // An enabled output with no gamma table is not tinted (the output's one colour matrix is the screen effects').
        for output in embedded.compositor.outputs() {
            if output.enabled
                && output.gamma_size == 0
                && embedded.told.borrow_mut().insert(output.id)
            {
                log::info!(
                    "night light: {} has no gamma table and is not tinted (the embed contract's other colour \
                     call, set_ctm, holds the screen effects' matrix)",
                    output.name
                );
            }
        }
        let kelvin = self.kelvin();
        let mut refused = 0;
        for output in &outputs {
            let sent = embedded.tinted.borrow().get(&output.id).copied();
            if sent == Some(Some(kelvin)) {
                continue;
            }
            if sent == Some(None) && embedded.unsupported.get_untracked() {
                refused += 1;
                continue;
            }
            let ramp = GammaRamp::from_temperature(output.size, kelvin, 1.0);
            let ramp = EmbeddedRamp::new(ramp.red, ramp.green, ramp.blue);
            match embedded.compositor.set_gamma(output.id, Some(ramp)) {
                Ok(()) => {
                    embedded.tinted.borrow_mut().insert(output.id, Some(kelvin));
                }
                Err(error) => {
                    if matches!(error, HostError::NotSupported(_)) {
                        embedded.unsupported.set(true);
                    } else if sent != Some(None) {
                        log::warn!("night light: {}: {error}", output.name);
                    }
                    embedded.tinted.borrow_mut().insert(output.id, None);
                    refused += 1;
                }
            }
        }
        let all_failed = !outputs.is_empty() && refused == outputs.len();
        self.enabled.set(!all_failed);
        if all_failed && !embedded.unsupported.get_untracked() {
            log::warn!("night light: no output takes the tint");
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
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
