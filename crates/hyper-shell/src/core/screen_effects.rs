// Ported from hyper-shell (Apache-2.0):
//   Core/ScreenEffects.qml
// See LICENSES/Apache-2.0.txt.
//
// The screen effects of quick settings: Color inversion, Color correction and Extra dim (SystemUI's
// ColorInversionTile, ColorCorrectionTile, ReduceBrightColorsTile), which Android applies as colour matrices on the
// whole display. The QML has the compositor draw them: the effects are composed into one fragment shader
// (screen_shader.js) that it writes to $XDG_RUNTIME_DIR/hyper-shell/screen-<hash>.frag and sets at run time as the
// compositor's decoration:screen_shader (again after each configuration reload). The matrices are for sRGB: the shader
// acts only on the monitors in sRGB mode (`j/monitors`, colorManagementPreset "srgb", read again when monitors come,
// go or the configuration reloads) and passes the others (HDR, wide gamut) through untouched; with no monitor in sRGB
// mode the tiles are not offered.
//
// PORT: the shell runs inside HyperWM (docs/SHELL-P7.md section 7.6), and the effects are one 3x3 colour matrix per
// output through `Compositor::set_ctm`, on the outputs in sRGB mode (`OutputInfo::color`) that take a matrix
// (`ctm_supported`); the others get the identity, as the shader passes them through untouched. The outputs come from
// the compositor's output events, not from `j/monitors`. The matrix (`ctm_plan`) is the shader's linear stage
// (`screen_shader::linear_matrix`: the correction, then extra dim, on linear light, which is what the CTM acts on). Two
// things a CTM cannot do are left out and reported in `limits` ([`NO_MATRIX`]): colour inversion (an affine map on the
// encoded colour: it needs an offset a 3x3 matrix has not) and a correction whose matrix has a negative component (the
// compositor refuses those, as HyperWM's CTM protocol does, protocols/ctm_control.rs). The embed contract (1.6) offers
// `set_ctm` and `set_gamma` only, so nothing else draws them. Nothing is faked: the tiles stay as the settings say,
// `limits` names what is not drawn, and the host's `NotSupported` makes the effects unavailable. Headless (no
// compositor) the effects are not offered. The settings are the split keys (`invert-colors`, `color-correction`,
// `last-color-correction`, `extra-dim`, `extra-dim-intensity`).
//
// Owner: p2-tiles-display; the embedded backend: shell-lock.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::{Rc, Weak};

use hyper_shell_logic::core::screen_shader::{
    self as shader, CORRECTIONS, Correction, Effects, SrgbOutputs,
};
use hypertk::embedded::contract::color::{Chromaticities, Ctm, Primaries, TransferFunction};
use hypertk::embedded::contract::{Event, HostError, OutputId};
use hypertk::embedded::services::{Change, Compositor};
use hypertk::{Memo, Prop, Subscription, batch};
use serde_json::{Value, json};

use crate::context::Shell;
use crate::core::settings::Settings;

/// Why an effect of `limits` is not drawn (logged once per effect).
pub const NO_MATRIX: &str = "the embed contract's colour matrix (Host::set_ctm) has no offset and takes no negative \
     component, and the contract has no other call to draw it";

/// The screen effects of quick settings: Color inversion, Color correction and Extra dim, on the outputs in sRGB mode,
/// drawn by HyperWM's colour matrix (what it cannot draw is in `limits`, [`NO_MATRIX`]).
pub struct ScreenEffects {
    /// `outputs`: the outputs in sRGB mode that take a matrix; `None` without a compositor.
    pub outputs: Prop<Option<SrgbOutputs>>,
    /// `available`: an output in sRGB mode takes a matrix, and the host did not answer `NotSupported`.
    pub available: Memo<bool>,
    /// `effects`: `screenShader.normalize` of the keys.
    pub effects: Memo<Effects>,
    /// `invert`.
    pub invert: Memo<bool>,
    /// `correction`: "none" or a mode's name.
    pub correction: Memo<String>,
    /// `extraDim`.
    pub extra_dim: Memo<bool>,
    /// `wanted`: the shader text the effects need, "" for none.
    pub wanted: Memo<String>,
    /// `applied`: the effects last given to the compositor as their shader text (`None`: nothing yet).
    pub applied: Prop<Option<String>>,
    /// The effects that are on and that the colour matrix cannot draw ("invert", "correction"), for [`NO_MATRIX`].
    pub limits: Memo<Vec<&'static str>>,
    /// The compositor and what was sent; `None` headless.
    embedded: Option<Embedded>,
    keys: Rc<Settings>,
    subscriptions: RefCell<Vec<Subscription>>,
    this: Weak<ScreenEffects>,
}

/// The colour matrix of the effects and what it cannot draw (docs/SHELL-P7.md section 7.6).
#[derive(Clone, Debug, PartialEq)]
pub struct CtmPlan {
    /// The matrix, row-major, for linear light: `screen_shader::linear_matrix` (the correction, then extra dim), or
    /// extra dim alone when the correction's matrix has a negative component.
    pub matrix: [f64; 9],
    /// The effects left out: "correction" (negative components) and "invert" (an offset).
    pub dropped: Vec<&'static str>,
}

impl CtmPlan {
    /// Whether the matrix changes nothing.
    pub fn is_identity(&self) -> bool {
        self.matrix == shader::IDENTITY
    }
}

/// A matrix the compositor takes: every component finite and not negative.
fn takes_matrix(matrix: &[f64; 9]) -> bool {
    matrix
        .iter()
        .all(|value| value.is_finite() && *value >= 0.0)
}

/// The colour matrix of `effects` for one output in sRGB mode.
pub fn ctm_plan(effects: &Effects) -> CtmPlan {
    let saved = effects_json(effects);
    let mut dropped = Vec::new();
    let mut matrix = shader::linear_matrix(Some(&saved));
    if !takes_matrix(&matrix) {
        // Extra dim alone: the same effects without the correction.
        let mut without = *effects;
        without.correction = Correction::None;
        matrix = shader::linear_matrix(Some(&effects_json(&without)));
        dropped.push("correction");
    }
    if effects.invert {
        dropped.push("invert");
    }
    CtmPlan { matrix, dropped }
}

/// The sRGB chromaticities (BT.709 primaries, D65 white).
const SRGB_CHROMATICITIES: Chromaticities = Chromaticities {
    red: (0.64, 0.33),
    green: (0.30, 0.60),
    blue: (0.15, 0.06),
    white: (0.3127, 0.3290),
};

/// How far explicit chromaticities may be from sRGB's and still count as sRGB.
const CHROMATICITY_TOLERANCE: f64 = 1e-3;

/// Whether explicit chromaticities are sRGB's within the tolerance.
fn is_srgb_chromaticities(found: &Chromaticities) -> bool {
    let close = |left: (f64, f64), right: (f64, f64)| {
        (left.0 - right.0).abs() <= CHROMATICITY_TOLERANCE
            && (left.1 - right.1).abs() <= CHROMATICITY_TOLERANCE
    };
    close(found.red, SRGB_CHROMATICITIES.red)
        && close(found.green, SRGB_CHROMATICITIES.green)
        && close(found.blue, SRGB_CHROMATICITIES.blue)
        && close(found.white, SRGB_CHROMATICITIES.white)
}

/// Whether an output is in sRGB mode, as HyperWM's `colorManagementPreset` "srgb" is: sRGB primaries, named or given
/// as chromaticities (the compositor describes its sRGB mode with the latter), and an SDR transfer (the sRGB curve,
/// gamma 2.2 or BT.1886: the compositor's SDR transfer is configurable).
fn in_srgb_mode(output: &hypertk::embedded::contract::output::OutputInfo) -> bool {
    let primaries = match &output.color.primaries {
        Primaries::Srgb => true,
        Primaries::Custom(found) => is_srgb_chromaticities(found),
        _ => false,
    };
    primaries
        && matches!(
            output.color.transfer,
            TransferFunction::Srgb | TransferFunction::Gamma22 | TransferFunction::Bt1886
        )
}

/// The enabled outputs that take a matrix, as `SrgbOutputs` names the sRGB ones: `all` when every enabled output is
/// one.
fn srgb_matrix_outputs(compositor: &Compositor) -> SrgbOutputs {
    let enabled: Vec<_> = compositor
        .outputs()
        .into_iter()
        .filter(|output| output.enabled)
        .collect();
    let ids: Vec<f64> = enabled
        .iter()
        .filter(|output| output.ctm_supported && in_srgb_mode(output))
        .map(|output| output.id.0 as f64)
        .collect();
    SrgbOutputs {
        all: !enabled.is_empty() && ids.len() == enabled.len(),
        ids,
    }
}

/// The embedded backend: the compositor, the matrices given, the effects already reported as left out.
struct Embedded {
    compositor: Compositor,
    /// The host answered `NotSupported`: the effects are unavailable.
    unsupported: Prop<bool>,
    /// What each output was given last (`None`: the identity, the default matrix).
    sent: RefCell<BTreeMap<OutputId, Option<[f64; 9]>>>,
    /// The left-out effects the log said so about.
    told: RefCell<BTreeSet<&'static str>>,
    /// The outputs the log said are left alone because they are not in sRGB mode.
    skipped: RefCell<BTreeSet<OutputId>>,
    reader: Rc<RefCell<Option<Compositor>>>,
    _subscription: hypertk::core::Subscription,
}

impl Embedded {
    /// Follows the outputs into `outputs`.
    fn new(compositor: Compositor, outputs: Prop<Option<SrgbOutputs>>) -> Embedded {
        // The subscription reads the outputs from the service, which owns it: the handle it holds is let go of when
        // this is dropped, which breaks the cycle.
        let reader = Rc::new(RefCell::new(Some(compositor.clone())));
        let subscription = {
            let reader = reader.clone();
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
                    let now = srgb_matrix_outputs(service);
                    if outputs.with(|old| old.as_ref() != Some(&now)) {
                        outputs.set(Some(now));
                    }
                }
            })
        };
        Embedded {
            compositor,
            unsupported: Prop::new(false),
            sent: RefCell::new(BTreeMap::new()),
            told: RefCell::new(BTreeSet::new()),
            skipped: RefCell::new(BTreeSet::new()),
            reader,
            _subscription: subscription,
        }
    }
}

impl Drop for Embedded {
    fn drop(&mut self) {
        self.reader.borrow_mut().take();
    }
}

/// The saved effects as the QML's object (`Settings.screenEffects`).
fn effects_json(effects: &Effects) -> Value {
    json!({
        "invert": effects.invert,
        "correction": effects.correction.name(),
        "lastCorrection": effects.last_correction.name(),
        "extraDim": effects.extra_dim,
        "extraDimIntensity": effects.extra_dim_intensity,
    })
}

/// A mode by its name ("none" or not a mode: `None`).
fn correction_named(name: &str) -> Option<Correction> {
    CORRECTIONS
        .into_iter()
        .find(|correction| correction.name() == name)
}

impl ScreenEffects {
    /// The singleton (`ShellContext::screen_effects`); reads the monitors and applies the saved effects.
    pub fn new(shell: &Shell) -> Rc<ScreenEffects> {
        let compositor = hypertk::embedded::current().map(|context| context.compositor().clone());
        ScreenEffects::with_compositor(shell, compositor)
    }

    /// The effects on a compositor given (`None`: headless, not offered); tests pass one over a recording host.
    pub(crate) fn with_compositor(
        shell: &Shell,
        compositor: Option<Compositor>,
    ) -> Rc<ScreenEffects> {
        let keys = shell.settings.clone();
        let outputs: Prop<Option<SrgbOutputs>> =
            Prop::new(compositor.as_ref().map(srgb_matrix_outputs));
        let embedded = compositor.map(|compositor| Embedded::new(compositor, outputs.clone()));
        let unsupported = embedded
            .as_ref()
            .map_or_else(|| Prop::new(false), |embedded| embedded.unsupported.clone());
        let available = {
            let (outputs, unsupported) = (outputs.clone(), unsupported.clone());
            Memo::new(move || {
                !unsupported.get()
                    && outputs.with(|outputs| {
                        outputs
                            .as_ref()
                            .is_some_and(|outputs| !outputs.ids.is_empty())
                    })
            })
        };
        let effects = {
            let keys = keys.clone();
            Memo::new(move || {
                shader::normalize(Some(&json!({
                    "invert": keys.invert_colors.get(),
                    "correction": keys.color_correction.get(),
                    "lastCorrection": keys.last_color_correction.get(),
                    "extraDim": keys.extra_dim.get(),
                    "extraDimIntensity": keys.extra_dim_intensity.get(),
                })))
            })
        };
        let invert = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.invert))
        };
        let correction = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.correction.name().to_owned()))
        };
        let extra_dim = {
            let effects = effects.clone();
            Memo::new(move || effects.with(|effects| effects.extra_dim))
        };
        let wanted = {
            let (effects, available, outputs) =
                (effects.clone(), available.clone(), outputs.clone());
            Memo::new(move || {
                let saved = effects_json(&effects.get());
                if shader::is_identity(Some(&saved)) || !available.get() {
                    return String::new();
                }
                outputs.with(|outputs| {
                    let outputs = outputs.as_ref().expect("available needs the outputs");
                    let only = (!outputs.all).then_some(outputs.ids.as_slice());
                    shader::source(Some(&saved), only)
                })
            })
        };
        let limits = {
            let effects = effects.clone();
            Memo::new(move || ctm_plan(&effects.get()).dropped)
        };
        let this = Rc::new_cyclic(|this: &Weak<ScreenEffects>| ScreenEffects {
            outputs,
            available,
            effects,
            invert,
            correction,
            extra_dim,
            wanted,
            applied: Prop::new(None),
            limits,
            embedded,
            keys,
            subscriptions: RefCell::new(Vec::new()),
            this: this.clone(),
        });
        this.connect();
        this
    }

    fn connect(&self) {
        let mut subscriptions = Vec::new();
        let weak = || self.this.clone();
        // `onWantedChanged: apply()`.
        {
            let weak = weak();
            subscriptions.push(self.wanted.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply();
                }
            }));
        }
        // The outputs changed (one came, went, was enabled or changed its colour mode). The shader text does not name
        // the outputs while every one is sRGB, so `wanted` does not change: the matrices are sent here.
        if self.embedded.is_some() {
            let weak = weak();
            subscriptions.push(self.outputs.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.reapply_embedded();
                }
            }));
        }
        // `Settings.onReadyChanged: apply()`.
        {
            let weak = weak();
            subscriptions.push(self.keys.ready.on_change(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply();
                }
            }));
        }
        *self.subscriptions.borrow_mut() = subscriptions;
        self.apply();
    }

    /// `update(changes)`: the effects with some values changed, written to their keys.
    pub fn update(&self, change: &dyn Fn(&mut Effects)) {
        let mut effects = self.effects.get_untracked();
        change(&mut effects);
        // One assignment of `Settings.screenEffects` in the QML: the keys change together.
        batch(|| {
            self.keys.invert_colors.set(effects.invert);
            self.keys
                .color_correction
                .set(effects.correction.name().to_owned());
            self.keys
                .last_color_correction
                .set(effects.last_correction.name().to_owned());
            self.keys.extra_dim.set(effects.extra_dim);
            self.keys
                .extra_dim_intensity
                .set(effects.extra_dim_intensity);
        });
    }

    /// `setInvert(on)`.
    pub fn set_invert(&self, on: bool) {
        self.update(&|effects| effects.invert = on);
    }

    /// `setExtraDim(on)`.
    pub fn set_extra_dim(&self, on: bool) {
        self.update(&|effects| effects.extra_dim = on);
    }

    /// `setCorrection(mode)`: a mode's name, or "none"; a mode is remembered for the tile to turn back on.
    pub fn set_correction(&self, mode: &str) {
        if mode == "none" {
            self.update(&|effects| effects.correction = Correction::None);
            return;
        }
        // `Settings.screenEffects` takes any text; normalize reads what is not a mode as none, and the mode to turn
        // back on as the default.
        let chosen = correction_named(mode);
        self.update(&|effects| {
            effects.correction = chosen.unwrap_or(Correction::None);
            effects.last_correction = chosen.unwrap_or(shader::DEFAULT_CORRECTION);
        });
    }

    /// `apply()`.
    pub fn apply(&self) {
        let wanted = self.wanted.get_untracked();
        let Some(embedded) = &self.embedded else {
            return;
        };
        if self.outputs.with(Option::is_none)
            || !self.keys.ready.get_untracked()
            || self.applied.get_untracked().as_deref() == Some(wanted.as_str())
        {
            return;
        }
        self.apply_embedded(embedded);
        self.applied.set(Some(wanted));
    }

    /// The matrices given again to the outputs as they are now; an output that already has its matrix is skipped.
    fn reapply_embedded(&self) {
        if let Some(embedded) = &self.embedded
            && self.keys.ready.get_untracked()
        {
            self.apply_embedded(embedded);
        }
    }

    /// The matrix of the effects on every output in sRGB mode that takes one, the identity on the others.
    fn apply_embedded(&self, embedded: &Embedded) {
        if embedded.unsupported.get_untracked() {
            return;
        }
        let plan = ctm_plan(&self.effects.get_untracked());
        for effect in &plan.dropped {
            if embedded.told.borrow_mut().insert(*effect) {
                log::info!("screen effects: {effect} is not drawn: {NO_MATRIX}");
            }
        }
        let outputs: Vec<_> = embedded
            .compositor
            .outputs()
            .into_iter()
            .filter(|output| output.enabled && output.ctm_supported)
            .collect();
        // An output that went away is let go of.
        embedded
            .sent
            .borrow_mut()
            .retain(|id, _| outputs.iter().any(|output| output.id == *id));
        for output in &outputs {
            if !plan.is_identity()
                && !in_srgb_mode(output)
                && embedded.skipped.borrow_mut().insert(output.id)
            {
                log::info!(
                    "screen effects: {} is not in sRGB mode (primaries {:?}, transfer {:?}) and is left as it is",
                    output.name,
                    output.color.primaries,
                    output.color.transfer
                );
            }
            let wanted = (in_srgb_mode(output) && !plan.is_identity()).then_some(plan.matrix);
            let sent = embedded.sent.borrow().get(&output.id).copied();
            // Nothing was ever sent and nothing is wanted: the output is left as it is.
            if sent == Some(wanted) || (sent.is_none() && wanted.is_none()) {
                continue;
            }
            match embedded.compositor.set_ctm(output.id, wanted.map(Ctm)) {
                Ok(()) => {
                    embedded.sent.borrow_mut().insert(output.id, wanted);
                }
                Err(HostError::NotSupported(_)) => embedded.unsupported.set(true),
                Err(error) => {
                    log::warn!("screen effects: {}: {error}", output.name);
                    // Not asked again until the matrix changes.
                    embedded.sent.borrow_mut().insert(output.id, wanted);
                }
            }
        }
    }

    /// The matrix an output was given last (tests).
    #[cfg(test)]
    pub(crate) fn sent(&self, output: OutputId) -> Option<Option<[f64; 9]>> {
        self.embedded
            .as_ref()
            .and_then(|embedded| embedded.sent.borrow().get(&output).copied())
    }
}

#[cfg(test)]
mod tests;
