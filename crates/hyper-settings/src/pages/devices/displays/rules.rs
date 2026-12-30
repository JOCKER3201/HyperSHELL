// hyper-shell, no QML counterpart: edits of one output's monitor rule, stored in the `monitors` list of HyperWM's
// `hyperwm.lua` (docs/SETTINGS.md sections 5.5 and 8.5): what a control of the Displays page changes, which changes ask
// "Keep these display settings?", the output's rule before the change (the one a revert writes back), and the ranges,
// choices and labels of the HDR fields. HyperWM does not clamp the HDR fields (its crates/compositor/src/config/
// lists.rs), so their ranges are the page's alone.
//
// Owner: settings-devices.

use hypertk_svc_hyperwm::Monitor;

use super::model::{mode_text, scale_text};
use crate::compositor::{MonitorRule, is_hdr_preset};
use crate::controls::{NumberParams, SpecialValue, Unit};

/// The variable refresh rate value that leaves an output to the global default (`misc:vrr`).
pub const VRR_DEFAULT: i64 = -1;

/// A luminance override that takes the display's own value from its EDID: HyperWM reads every negative value so
/// (its `Monitor::max_luminance` and the others) and writes -1 as their default.
pub const FROM_EDID: SpecialValue = SpecialValue {
    value: -1.0,
    label: "From EDID",
};

/// SDR content's brightness in an HDR preset (`sdrbrightness`): a factor from 0.1 to 10, 1 leaving it as it is.
pub const SDR_BRIGHTNESS: NumberParams = NumberParams {
    min: 0.1,
    max: 10.0,
    step: 0.01,
    decimals: 2,
    integer: false,
    unit: Unit::Factor,
};

/// SDR content's saturation in an HDR preset (`sdrsaturation`): a factor from 0 (grey) to 4, 1 leaving it as it is.
pub const SDR_SATURATION: NumberParams = NumberParams {
    min: 0.0,
    max: 4.0,
    step: 0.01,
    decimals: 2,
    integer: false,
    unit: Unit::Factor,
};

/// SDR content's white in an HDR preset (`sdr_max_luminance`, an integer): whole nits from 40 to 10000.
pub const SDR_WHITE: NumberParams = NumberParams {
    min: 40.0,
    max: 10_000.0,
    step: 1.0,
    decimals: 0,
    integer: true,
    unit: Unit::Suffix("nits"),
};

/// SDR content's black in an HDR preset (`sdr_min_luminance`, a double): nits from 0 to 5 in steps of 0.0001.
pub const SDR_BLACK: NumberParams = NumberParams {
    min: 0.0,
    max: 5.0,
    step: 0.0001,
    decimals: 4,
    integer: false,
    unit: Unit::Suffix("nits"),
};

/// The peak and the frame-average peak luminance overrides (`max_luminance`, `max_avg_luminance`, integers): whole
/// nits from 80 to 10000, and [`FROM_EDID`] below them.
pub const PEAK: NumberParams = NumberParams {
    min: 80.0,
    max: 10_000.0,
    step: 1.0,
    decimals: 0,
    integer: true,
    unit: Unit::Suffix("nits"),
};

/// The minimum luminance override (`min_luminance`, a double): nits from 0 to 5 in steps of 0.0001, and
/// [`FROM_EDID`] below them (0 is a black the display reaches, not the EDID's).
pub const MINIMUM: NumberParams = NumberParams {
    min: 0.0,
    max: 5.0,
    step: 0.0001,
    decimals: 4,
    integer: false,
    unit: Unit::Suffix("nits"),
};

/// HyperWM's HDR colour presets (`cm`) and their labels.
pub const HDR_PRESETS: [(&str, &str); 2] = [
    ("hdr", "HDR, standard primaries"),
    ("hdredid", "HDR, the display's own primaries"),
];

/// HyperWM's SDR colour presets and their labels (its helpers/cm_type.rs).
pub const SDR_PRESETS: [(&str, &str); 7] = [
    ("auto", "Automatic"),
    ("srgb", "sRGB"),
    ("wide", "Wide gamut (BT.2020)"),
    ("edid", "The display's own primaries"),
    ("dcip3", "DCI-P3"),
    ("dp3", "Display P3"),
    ("adobe", "Adobe RGB"),
];

/// The transfer functions of an output's SDR presets (`sdr_eotf`) and their labels: HyperWM's `default` is sRGB and
/// its `auto` the transfer function of `render:cm_sdr_eotf` (`choose_tf` in its output/monitor.rs).
pub const SDR_EOTFS: [(&str, &str); 5] = [
    ("default", "Default (sRGB)"),
    ("auto", "Same as all displays"),
    ("srgb", "sRGB"),
    ("gamma22", "Gamma 2.2"),
    ("gamma22force", "Gamma 2.2, forced"),
];

/// The values of an EDID override (`supports_hdr`, `supports_wide_color`) and their labels: HyperWM reads 1 as on,
/// -1 as off and anything else as what the EDID says.
pub const SUPPORT: [(i64, &str); 3] = [(0, "From EDID"), (1, "Force on"), (-1, "Force off")];

/// The colour presets the preset dropdown offers: the HDR ones while the output is in HDR, else the SDR ones.
pub fn presets(hdr: bool) -> &'static [(&'static str, &'static str)] {
    if hdr { &HDR_PRESETS } else { &SDR_PRESETS }
}

/// The preset dropdown's entry: the stored preset when it is one of those offered, else the output's resolved one
/// (`colorManagementPreset`).
pub fn preset_index(hdr: bool, stored: Option<&str>, live: &str) -> Option<usize> {
    let offered = presets(hdr);
    let find = |cm: &str| offered.iter().position(|(value, _)| *value == cm);
    stored.and_then(find).or_else(|| find(live))
}

/// A stored SDR transfer function by its name: HyperWM also reads the numbers of its table (`0` default, `1`
/// gamma22, `2` gamma22force, `3` srgb; its helpers/transfer_function.rs).
pub fn sdr_eotf_name(stored: &str) -> &str {
    match stored {
        "0" => "default",
        "1" => "gamma22",
        "2" => "gamma22force",
        "3" => "srgb",
        other => other,
    }
}

/// The SDR transfer function dropdown's entry for a stored value.
pub fn sdr_eotf_index(stored: &str) -> Option<usize> {
    let name = sdr_eotf_name(stored);
    SDR_EOTFS.iter().position(|(value, _)| *value == name)
}

/// The entry of an EDID override's dropdown (anything but 1 and -1 follows the EDID).
pub fn support_index(value: i64) -> usize {
    SUPPORT
        .iter()
        .position(|(known, _)| *known == value)
        .unwrap_or(0)
}

/// The value an output's card shows for a field: the stored rule's (what this page stored last), else the one the
/// output reports, else HyperWM's default of the field.
pub fn shown<T>(stored: Option<T>, live: Option<T>, default: T) -> T {
    stored.or(live).unwrap_or(default)
}

/// One change of an output.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Turn the output on or off.
    Enabled(bool),
    /// A size and a refresh rate.
    Mode((u32, u32), f64),
    /// The scale.
    Scale(f64),
    /// wl_output's transform number (0 to 7).
    Transform(i64),
    /// The position of the output's top-left corner in the layout.
    Position(i32, i32),
    /// Mirror another output (`None`: stop mirroring).
    Mirror(Option<String>),
    /// Variable refresh rate: -1 (the global default) to 3.
    Vrr(i64),
    /// Ten bits per colour (else eight).
    TenBit(bool),
    /// HDR: the colour preset `hdr` (an output in `hdredid` stays in it); off, the SDR preset the output had before
    /// ([`apply_restoring`]), else `srgb`.
    Hdr(bool),
    /// The colour preset (`cm`); an HDR preset asks for ten bits, as [`Change::Hdr`] does.
    Preset(String),
    /// SDR content's brightness in HDR mode.
    SdrBrightness(f64),
    /// SDR content's saturation in HDR mode.
    SdrSaturation(f64),
    /// SDR content's white in HDR mode, in nits.
    SdrMaxLuminance(i64),
    /// SDR content's black in HDR mode, in nits (written at full precision).
    SdrMinLuminance(f64),
    /// The transfer function of the output's SDR presets.
    SdrEotf(String),
    /// The peak luminance in nits; -1: the EDID's.
    MaxLuminance(i64),
    /// The frame-average peak luminance in nits; -1: the EDID's.
    MaxAvgLuminance(i64),
    /// The minimum luminance in nits (written at full precision); -1: the EDID's.
    MinLuminance(f64),
    /// HDR support: 1 forced on, -1 forced off, 0 the EDID's.
    SupportsHdr(i64),
    /// Wide colour support: 1 forced on, -1 forced off, 0 the EDID's.
    SupportsWideColor(i64),
}

impl Change {
    /// Whether the change can leave the user without a usable screen (so it asks for a confirmation): the mode, the
    /// position, the scale, the orientation and turning an output on or off.
    pub fn needs_confirmation(&self) -> bool {
        matches!(
            self,
            Change::Enabled(_)
                | Change::Mode(..)
                | Change::Scale(_)
                | Change::Transform(_)
                | Change::Position(..)
        )
    }
}

/// The rule after a change; the fields the change does not touch are kept. HDR off goes to `srgb`
/// ([`apply_restoring`] restores the preset the output had).
pub fn apply(rule: &MonitorRule, change: &Change) -> MonitorRule {
    apply_restoring(rule, change, None)
}

/// [`apply`], with `sdr_preset` the colour preset HDR off restores (the one the output had when HDR was turned on;
/// `None`: `srgb`, HyperWM's default).
pub fn apply_restoring(
    rule: &MonitorRule,
    change: &Change,
    sdr_preset: Option<&str>,
) -> MonitorRule {
    let mut next = rule.clone();
    match change {
        Change::Enabled(on) => next.disabled = Some(!on),
        Change::Mode(size, rate) => next.mode = Some(mode_text(*size, *rate)),
        Change::Scale(scale) => next.scale = Some(scale_text(*scale)),
        Change::Transform(transform) => next.transform = Some(*transform),
        Change::Position(x, y) => next.position = Some(format!("{x}x{y}")),
        Change::Mirror(target) => next.mirror = Some(target.clone().unwrap_or_default()),
        Change::Vrr(vrr) => next.vrr = Some(*vrr),
        Change::TenBit(on) => next.bitdepth = Some(if *on { 10 } else { 8 }),
        Change::Hdr(true) => {
            // `hdredid` (HDR with the EDID's primaries) is HDR already; any other preset becomes `hdr`.
            if !rule.cm.as_deref().is_some_and(is_hdr_preset) {
                next.cm = Some("hdr".to_owned());
            }
            // HDR needs a ten bit format.
            next.bitdepth = Some(10);
        }
        Change::Hdr(false) => {
            // An SDR preset the rule has stays (the output shows HDR for another reason); an HDR one, or none (the
            // output's HDR came from HyperWM's state), goes back to the SDR preset.
            if rule.cm.as_deref().is_none_or(is_hdr_preset) {
                next.cm = Some(
                    sdr_preset
                        .filter(|cm| !is_hdr_preset(cm))
                        .unwrap_or("srgb")
                        .to_owned(),
                );
            }
        }
        Change::Preset(cm) => {
            next.cm = Some(cm.clone());
            if is_hdr_preset(cm) {
                next.bitdepth = Some(10);
            }
        }
        Change::SdrBrightness(value) => next.sdrbrightness = Some(round2(*value)),
        Change::SdrSaturation(value) => next.sdrsaturation = Some(round2(*value)),
        Change::SdrMaxLuminance(nits) => next.sdr_max_luminance = Some(*nits),
        Change::SdrMinLuminance(nits) => next.sdr_min_luminance = Some(*nits),
        Change::SdrEotf(eotf) => next.sdr_eotf = Some(eotf.clone()),
        Change::MaxLuminance(nits) => next.max_luminance = Some(*nits),
        Change::MaxAvgLuminance(nits) => next.max_avg_luminance = Some(*nits),
        Change::MinLuminance(nits) => next.min_luminance = Some(*nits),
        Change::SupportsHdr(value) => next.supports_hdr = Some(*value),
        Change::SupportsWideColor(value) => next.supports_wide_color = Some(*value),
    }
    next
}

/// Two decimals: the step of the SDR brightness and saturation sliders. The fractional luminances
/// (`sdr_min_luminance`, `min_luminance`) are written as they come, at full precision.
fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The stored rule HyperWM applies to an output: its own (named by its connector), else the rule for every output no
/// other rule names (an empty `output`; HyperWM's `MonitorRuleManager`). A rule that names an output by its `desc:`
/// is not matched here.
pub fn rule_for<'a>(rules: &'a [MonitorRule], name: &str) -> Option<&'a MonitorRule> {
    rules
        .iter()
        .find(|rule| rule.output == name)
        .or_else(|| rules.iter().find(|rule| rule.output.is_empty()))
}

/// The rule an edit starts from: the output as it is now, with every field the stored rule sets over it. The stored
/// rule is what this page stored last, so it wins over a state the compositor has not reported yet (HyperWM applies
/// it at the reload the write causes) and over what HyperWM keeps of an output that is off.
///
/// Three fields of the live output are not what a rule says and are corrected here: the output's `vrr` is whether
/// adaptive sync is active right now (a rule's is the output's own setting, and without one it follows `misc:vrr`);
/// the mirrored output is named by `mirror` (the caller resolves `mirrorOf`'s id), so that an output mirrored by the
/// user's own configuration keeps mirroring; and an output without a usable mode (one that was never on) gets none,
/// so that HyperWM picks its preferred mode instead of being told `0x0@0`.
pub fn base_rule(
    live: &Monitor,
    stored: Option<&MonitorRule>,
    mirror: Option<&str>,
) -> MonitorRule {
    let mut rule = MonitorRule::from_monitor(live);
    rule.vrr = Some(VRR_DEFAULT);
    rule.mirror = mirror.map(str::to_owned);
    if live.width <= 0 || live.height <= 0 || live.refresh_rate <= 0.0 {
        rule.mode = None;
    }
    let Some(stored) = stored else {
        return rule;
    };
    rule.mode = stored.mode.clone().or(rule.mode);
    rule.position = stored.position.clone().or(rule.position);
    rule.scale = stored.scale.clone().or(rule.scale);
    rule.transform = stored.transform.or(rule.transform);
    rule.disabled = stored.disabled.or(rule.disabled);
    rule.mirror = stored.mirror.clone().or(rule.mirror);
    rule.bitdepth = stored.bitdepth.or(rule.bitdepth);
    rule.cm = stored.cm.clone().or(rule.cm);
    rule.sdrbrightness = stored.sdrbrightness.or(rule.sdrbrightness);
    rule.sdrsaturation = stored.sdrsaturation.or(rule.sdrsaturation);
    rule.vrr = stored.vrr.or(rule.vrr);
    // The fields the live output does not report as configured come from the stored rule only, and so does every
    // field the page does not model: an edit keeps them all.
    rule.sdr_eotf = stored.sdr_eotf.clone();
    rule.icc = stored.icc.clone();
    rule.supports_wide_color = stored.supports_wide_color;
    rule.supports_hdr = stored.supports_hdr;
    rule.sdr_min_luminance = stored.sdr_min_luminance;
    rule.sdr_max_luminance = stored.sdr_max_luminance;
    rule.min_luminance = stored.min_luminance;
    rule.max_luminance = stored.max_luminance;
    rule.max_avg_luminance = stored.max_avg_luminance;
    rule.other = stored.other.clone();
    rule
}

/// Whether the output is turned off in the live state of the compositor.
pub fn is_disabled(live: &Monitor) -> bool {
    live.disabled
}

/// How many outputs are on (the last one cannot be turned off).
pub fn enabled_count(monitors: &[Monitor]) -> usize {
    monitors.iter().filter(|monitor| !monitor.disabled).count()
}

/// Whether the output may be turned off: it is not the only one that is on.
pub fn can_disable(monitors: &[Monitor], name: &str) -> bool {
    let on = enabled_count(monitors);
    let is_on = monitors
        .iter()
        .any(|monitor| monitor.name == name && !monitor.disabled);
    !is_on || on > 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> MonitorRule {
        MonitorRule {
            output: "DP-1".to_owned(),
            mode: Some("2560x1440@144".to_owned()),
            position: Some("0x0".to_owned()),
            scale: Some("1".to_owned()),
            transform: Some(0),
            disabled: Some(false),
            bitdepth: Some(8),
            cm: Some("srgb".to_owned()),
            vrr: Some(VRR_DEFAULT),
            ..MonitorRule::default()
        }
    }

    #[test]
    fn changes_touch_only_their_own_field() {
        let base = rule();
        let next = apply(&base, &Change::Scale(1.25));
        assert_eq!(next.scale.as_deref(), Some("1.25"));
        assert_eq!(
            MonitorRule {
                scale: base.scale.clone(),
                ..next
            },
            base
        );
        assert_eq!(
            apply(&base, &Change::Mode((1920, 1080), 59.94))
                .mode
                .as_deref(),
            Some("1920x1080@59.94")
        );
        assert_eq!(apply(&base, &Change::Transform(3)).transform, Some(3));
        assert_eq!(
            apply(&base, &Change::Position(-1280, 200))
                .position
                .as_deref(),
            Some("-1280x200")
        );
        assert_eq!(apply(&base, &Change::Enabled(false)).disabled, Some(true));
        assert_eq!(apply(&base, &Change::Vrr(2)).vrr, Some(2));
        assert_eq!(apply(&base, &Change::TenBit(true)).bitdepth, Some(10));
        assert_eq!(apply(&base, &Change::TenBit(false)).bitdepth, Some(8));
    }

    #[test]
    fn the_stored_rule_wins_over_a_live_state_that_is_not_reported_yet() {
        let mut live = crate::pages::devices::testkit::monitor(
            "DP-1",
            "Acme Corp.",
            "Wide 27",
            2560,
            1440,
            0,
            0,
        );
        live.transform = 1;
        live.scale = 2.0;
        let stored = MonitorRule {
            output: "DP-1".to_owned(),
            transform: Some(0),
            scale: Some("1.25".to_owned()),
            ..MonitorRule::default()
        };
        let base = base_rule(&live, Some(&stored), None);
        assert_eq!(base.transform, Some(0));
        assert_eq!(base.scale.as_deref(), Some("1.25"));
        // What the stored rule leaves out is the output's own: its position.
        assert_eq!(base.position.as_deref(), Some("0x0"));
        // Without a stored rule the output is as it is now.
        let fresh = base_rule(&live, None, None);
        assert_eq!(fresh.transform, Some(1));
        assert_eq!(fresh.output, "DP-1");
    }

    #[test]
    fn an_edit_does_not_pin_the_output_to_whether_adaptive_sync_is_active_now() {
        // `vrr` in `j/monitors` is whether adaptive sync is on at this moment; a rule's is the output's own setting
        // (-1 follows `misc:vrr`: the `vrr` field of HyperWM's monitor list, crates/config/src/schema/lists.rs).
        let mut live =
            crate::pages::devices::testkit::monitor("DP-1", "Acme", "Wide", 2560, 1440, 0, 0);
        live.vrr = true;
        assert_eq!(base_rule(&live, None, None).vrr, Some(VRR_DEFAULT));
        // A stored setting of the output wins.
        let stored = MonitorRule {
            output: "DP-1".to_owned(),
            vrr: Some(2),
            ..MonitorRule::default()
        };
        assert_eq!(base_rule(&live, Some(&stored), None).vrr, Some(2));
    }

    #[test]
    fn an_output_that_mirrors_keeps_mirroring_and_one_never_on_gets_no_mode() {
        let mut live =
            crate::pages::devices::testkit::monitor("DP-2", "Acme", "Wide", 1920, 1080, 0, 0);
        assert_eq!(
            base_rule(&live, None, Some("DP-1")).mirror.as_deref(),
            Some("DP-1")
        );
        assert_eq!(base_rule(&live, None, None).mirror, None);
        // A stored "no mirror" (an empty name) wins over the live state.
        let stored = MonitorRule {
            output: "DP-2".to_owned(),
            mirror: Some(String::new()),
            ..MonitorRule::default()
        };
        assert_eq!(
            base_rule(&live, Some(&stored), Some("DP-1"))
                .mirror
                .as_deref(),
            Some("")
        );
        // An output HyperWM never turned on reports a size of 0: no `0x0@0` mode is stored.
        live.width = 0;
        live.height = 0;
        live.refresh_rate = 0.0;
        live.disabled = true;
        let rule = base_rule(&live, None, None);
        assert_eq!(rule.mode, None);
        let on = apply(&rule, &Change::Enabled(true));
        assert_eq!(on.disabled, Some(false));
        assert_eq!(on.mode, None);
        assert!(on.to_entry().lookup("mode").is_none(), "{on:?}");
    }

    #[test]
    fn mirroring_an_output_and_stopping_it() {
        let base = rule();
        assert_eq!(
            apply(&base, &Change::Mirror(Some("DP-2".to_owned())))
                .mirror
                .as_deref(),
            Some("DP-2")
        );
        assert_eq!(
            apply(&base, &Change::Mirror(None)).mirror.as_deref(),
            Some("")
        );
    }

    #[test]
    fn hdr_switches_the_preset_and_asks_for_ten_bits() {
        let on = apply(&rule(), &Change::Hdr(true));
        assert_eq!(on.cm.as_deref(), Some("hdr"));
        assert_eq!(on.bitdepth, Some(10));
        let off = apply(&on, &Change::Hdr(false));
        assert_eq!(off.cm.as_deref(), Some("srgb"));
        // Ten bits stay: the user switches them off on their own.
        assert_eq!(off.bitdepth, Some(10));
    }

    #[test]
    fn hdr_keeps_hdredid_and_off_restores_the_sdr_preset_the_output_had() {
        let edid = MonitorRule {
            cm: Some("edid".to_owned()),
            ..rule()
        };
        let on = apply(&edid, &Change::Hdr(true));
        assert_eq!(on.cm.as_deref(), Some("hdr"));
        // Off goes back to the preset the output had, not to srgb.
        let off = apply_restoring(&on, &Change::Hdr(false), Some("edid"));
        assert_eq!(off.cm.as_deref(), Some("edid"));
        // An HDR preset is no SDR preset to restore.
        let off = apply_restoring(&on, &Change::Hdr(false), Some("hdredid"));
        assert_eq!(off.cm.as_deref(), Some("srgb"));
        // `hdredid` is HDR already: turning HDR on keeps it.
        let hdredid = MonitorRule {
            cm: Some("hdredid".to_owned()),
            ..rule()
        };
        assert_eq!(
            apply(&hdredid, &Change::Hdr(true)).cm.as_deref(),
            Some("hdredid")
        );
        assert_eq!(
            apply_restoring(&hdredid, &Change::Hdr(false), Some("wide"))
                .cm
                .as_deref(),
            Some("wide")
        );
    }

    #[test]
    fn an_edit_keeps_every_field_of_the_stored_rule() {
        let live =
            crate::pages::devices::testkit::monitor("DP-3", "Acme", "OLED 32", 3840, 2160, 0, 0);
        let stored = MonitorRule {
            output: "DP-3".to_owned(),
            cm: Some("hdredid".to_owned()),
            supports_hdr: Some(1),
            max_luminance: Some(1040),
            sdr_max_luminance: Some(203),
            sdr_eotf: Some("gamma22".to_owned()),
            other: vec![("kiosk".to_owned(), hypertk::dconf::Variant::Boolean(false))],
            ..MonitorRule::default()
        };
        let next = apply(&base_rule(&live, Some(&stored), None), &Change::Scale(1.5));
        assert_eq!(next.scale.as_deref(), Some("1.5"));
        assert_eq!(next.cm.as_deref(), Some("hdredid"));
        assert_eq!(next.supports_hdr, Some(1));
        assert_eq!(next.max_luminance, Some(1040));
        assert_eq!(next.sdr_max_luminance, Some(203));
        assert_eq!(next.sdr_eotf.as_deref(), Some("gamma22"));
        assert_eq!(next.other, stored.other);
        // Without a stored rule no colour preset is pinned: the live one is the resolved preset.
        assert_eq!(base_rule(&live, None, None).cm, None);
    }

    #[test]
    fn sdr_values_are_rounded_to_two_decimals() {
        let next = apply(&rule(), &Change::SdrBrightness(1.2349999));
        assert_eq!(next.sdrbrightness, Some(1.23));
        assert_eq!(
            apply(&rule(), &Change::SdrSaturation(0.5)).sdrsaturation,
            Some(0.5)
        );
    }

    #[test]
    fn only_the_risky_changes_ask_for_a_confirmation() {
        for change in [
            Change::Enabled(false),
            Change::Mode((1920, 1080), 60.0),
            Change::Scale(2.0),
            Change::Transform(1),
            Change::Position(0, 0),
        ] {
            assert!(change.needs_confirmation(), "{change:?}");
        }
        for change in [
            Change::Mirror(None),
            Change::Vrr(1),
            Change::TenBit(true),
            Change::Hdr(true),
            Change::Preset("hdredid".to_owned()),
            Change::SdrBrightness(1.0),
            Change::SdrSaturation(1.0),
            Change::SdrMaxLuminance(250),
            Change::SdrMinLuminance(0.5),
            Change::SdrEotf("srgb".to_owned()),
            Change::MaxLuminance(-1),
            Change::MaxAvgLuminance(300),
            Change::MinLuminance(0.0),
            Change::SupportsHdr(1),
            Change::SupportsWideColor(-1),
        ] {
            assert!(!change.needs_confirmation(), "{change:?}");
        }
    }

    #[test]
    fn an_output_without_a_rule_of_its_own_takes_the_rule_for_every_output() {
        let every = MonitorRule {
            output: String::new(),
            max_luminance: Some(1200),
            sdr_eotf: Some("gamma22".to_owned()),
            ..MonitorRule::default()
        };
        let own = MonitorRule {
            output: "DP-1".to_owned(),
            cm: Some("hdr".to_owned()),
            ..MonitorRule::default()
        };
        let rules = [every.clone(), own.clone()];
        assert_eq!(rule_for(&rules, "DP-1"), Some(&own));
        assert_eq!(rule_for(&rules, "DP-2"), Some(&every));
        assert_eq!(rule_for(std::slice::from_ref(&own), "DP-2"), None);
        // An edit of such an output starts from that rule: the output's own new rule keeps what it had from it.
        let live =
            crate::pages::devices::testkit::monitor("DP-2", "Acme", "Wide", 1920, 1080, 2560, 0);
        let next = apply(
            &base_rule(&live, rule_for(&rules, "DP-2"), None),
            &Change::SdrMaxLuminance(300),
        );
        assert_eq!(next.output, "DP-2");
        assert_eq!(next.sdr_max_luminance, Some(300));
        assert_eq!(next.max_luminance, Some(1200));
        assert_eq!(next.sdr_eotf.as_deref(), Some("gamma22"));
    }

    #[test]
    fn each_hdr_change_writes_its_own_field_and_keeps_the_others() {
        let base = rule();
        let only = |change: Change, expected: MonitorRule| {
            assert_eq!(apply(&base, &change), expected, "{change:?}");
        };
        only(
            Change::SdrMaxLuminance(350),
            MonitorRule {
                sdr_max_luminance: Some(350),
                ..base.clone()
            },
        );
        only(
            Change::SdrMinLuminance(0.0003),
            MonitorRule {
                sdr_min_luminance: Some(0.0003),
                ..base.clone()
            },
        );
        only(
            Change::SdrEotf("auto".to_owned()),
            MonitorRule {
                sdr_eotf: Some("auto".to_owned()),
                ..base.clone()
            },
        );
        only(
            Change::MaxLuminance(1500),
            MonitorRule {
                max_luminance: Some(1500),
                ..base.clone()
            },
        );
        only(
            Change::MaxAvgLuminance(400),
            MonitorRule {
                max_avg_luminance: Some(400),
                ..base.clone()
            },
        );
        only(
            Change::MinLuminance(0.0),
            MonitorRule {
                min_luminance: Some(0.0),
                ..base.clone()
            },
        );
        only(
            Change::SupportsHdr(1),
            MonitorRule {
                supports_hdr: Some(1),
                ..base.clone()
            },
        );
        only(
            Change::SupportsWideColor(-1),
            MonitorRule {
                supports_wide_color: Some(-1),
                ..base.clone()
            },
        );
        // An SDR preset changes the preset alone; an HDR one asks for ten bits, as the HDR switch does.
        only(
            Change::Preset("wide".to_owned()),
            MonitorRule {
                cm: Some("wide".to_owned()),
                ..base.clone()
            },
        );
        only(
            Change::Preset("hdredid".to_owned()),
            MonitorRule {
                cm: Some("hdredid".to_owned()),
                bitdepth: Some(10),
                ..base.clone()
            },
        );
    }

    #[test]
    fn from_edid_is_written_as_hyperwms_minus_one() {
        use crate::compositor::monitor_field_default;
        use hypertk::dconf::Variant;
        // HyperWM's defaults of the three overrides are the EDID's values, -1.
        assert_eq!(FROM_EDID.value, -1.0);
        assert_eq!(
            monitor_field_default("max_luminance"),
            Some(Variant::Int64(FROM_EDID.value as i64))
        );
        assert_eq!(
            monitor_field_default("max_avg_luminance"),
            Some(Variant::Int64(FROM_EDID.value as i64))
        );
        assert_eq!(
            monitor_field_default("min_luminance"),
            Some(Variant::Double(FROM_EDID.value))
        );
        // Back to the EDID's value from an override: -1 in the entry, which HyperWM reads as "as reported".
        let overridden = MonitorRule {
            max_luminance: Some(1500),
            max_avg_luminance: Some(400),
            min_luminance: Some(0.0),
            ..rule()
        };
        let edid = apply(
            &apply(
                &apply(&overridden, &Change::MaxLuminance(FROM_EDID.value as i64)),
                &Change::MaxAvgLuminance(FROM_EDID.value as i64),
            ),
            &Change::MinLuminance(FROM_EDID.value),
        );
        assert_eq!(edid.max_luminance, Some(-1));
        assert_eq!(edid.max_avg_luminance, Some(-1));
        assert_eq!(edid.min_luminance, Some(-1.0));
        let entry = edid.to_entry();
        let field = |name: &str| {
            entry
                .lookup(name)
                .map(|value| value.as_variant().unwrap_or(value).clone())
        };
        assert_eq!(field("max_luminance"), Some(Variant::Int64(-1)));
        assert_eq!(field("min_luminance"), Some(Variant::Double(-1.0)));
        // 0 is a real minimum (a display that reaches black), the EDID's value lies below the range.
        assert_eq!((FROM_EDID.value, MINIMUM.min), (-1.0, 0.0));
    }

    #[test]
    fn the_fractional_luminances_keep_full_precision_and_the_factors_two_decimals() {
        let black = apply(&rule(), &Change::SdrMinLuminance(0.00012345));
        assert_eq!(black.sdr_min_luminance, Some(0.00012345));
        let minimum = apply(&rule(), &Change::MinLuminance(0.000_123_456_7));
        assert_eq!(minimum.min_luminance, Some(0.000_123_456_7));
        // Through the list entry too.
        let read = MonitorRule::from_entry(&minimum.to_entry()).expect("a rule");
        assert_eq!(read.min_luminance, Some(0.000_123_456_7));
        let read = MonitorRule::from_entry(&black.to_entry()).expect("a rule");
        assert_eq!(read.sdr_min_luminance, Some(0.00012345));
        assert_eq!(
            apply(&rule(), &Change::SdrBrightness(2.345678)).sdrbrightness,
            Some(2.35)
        );
    }

    #[test]
    fn the_ranges_are_far_wider_than_before_and_hold_hyperwms_defaults() {
        // The earlier sliders ran from 0.5 to 2. HyperWM clamps none of these fields; the page offers these ranges.
        assert_eq!((SDR_BRIGHTNESS.min, SDR_BRIGHTNESS.max), (0.1, 10.0));
        assert_eq!((SDR_SATURATION.min, SDR_SATURATION.max), (0.0, 4.0));
        assert_eq!(
            (SDR_WHITE.min, SDR_WHITE.max, SDR_WHITE.step),
            (40.0, 10_000.0, 1.0)
        );
        assert_eq!(
            (SDR_BLACK.min, SDR_BLACK.max, SDR_BLACK.step),
            (0.0, 5.0, 0.0001)
        );
        assert_eq!((PEAK.min, PEAK.max, PEAK.step), (80.0, 10_000.0, 1.0));
        assert_eq!((MINIMUM.min, MINIMUM.max, MINIMUM.step), (0.0, 5.0, 0.0001));
        // The integer fields of HyperWM's list are written whole, the doubles with four decimals.
        assert_eq!(
            (
                SDR_WHITE.integer,
                PEAK.integer,
                SDR_BLACK.integer,
                MINIMUM.integer
            ),
            (true, true, false, false)
        );
        assert_eq!((SDR_BLACK.decimals, MINIMUM.decimals), (4, 4));
        // HyperWM's defaults of the fields lie inside them.
        let within = |params: &NumberParams, name: &str| {
            let default = crate::compositor::monitor_field_default(name)
                .as_ref()
                .and_then(crate::controls::number_of)
                .unwrap_or_else(|| panic!("{name} has a numeric default"));
            assert!(
                params.min <= default && default <= params.max,
                "{name}: {default}"
            );
        };
        within(&SDR_BRIGHTNESS, "sdrbrightness");
        within(&SDR_SATURATION, "sdrsaturation");
        within(&SDR_WHITE, "sdr_max_luminance");
        within(&SDR_BLACK, "sdr_min_luminance");
    }

    #[test]
    fn the_preset_dropdown_offers_the_hdr_presets_in_hdr_and_the_sdr_ones_otherwise() {
        let values = |hdr: bool| {
            presets(hdr)
                .iter()
                .map(|(value, _)| *value)
                .collect::<Vec<_>>()
        };
        assert_eq!(values(true), ["hdr", "hdredid"]);
        assert!(values(false).iter().all(|value| !is_hdr_preset(value)));
        // The stored preset wins when it is offered, else the resolved one the output reports.
        assert_eq!(preset_index(true, Some("hdredid"), "hdr"), Some(1));
        assert_eq!(preset_index(true, None, "hdr"), Some(0));
        assert_eq!(preset_index(false, Some("edid"), "srgb"), Some(3));
        // An HDR preset stored for an output that shows SDR (it cannot do HDR): its resolved SDR preset.
        assert_eq!(preset_index(false, Some("hdr"), "srgb"), Some(1));
        assert_eq!(preset_index(false, None, "unknown"), None);
        // Every preset HyperWM knows is in one of the two lists.
        for cm in [
            "auto", "srgb", "wide", "edid", "hdr", "hdredid", "dcip3", "dp3", "adobe",
        ] {
            assert!(
                preset_index(is_hdr_preset(cm), Some(cm), "").is_some(),
                "{cm}"
            );
        }
    }

    #[test]
    fn transfer_functions_and_edid_overrides_read_hyperwms_spellings() {
        // The names, and the numbers HyperWM's table also reads.
        assert_eq!(sdr_eotf_index("default"), Some(0));
        assert_eq!(sdr_eotf_index("auto"), Some(1));
        assert_eq!(sdr_eotf_index("gamma22"), Some(3));
        assert_eq!(sdr_eotf_index("1"), Some(3));
        assert_eq!(sdr_eotf_index("2"), Some(4));
        assert_eq!(sdr_eotf_index("3"), Some(2));
        assert_eq!(sdr_eotf_index("bogus"), None);
        // HyperWM's default is the dropdown's first entry.
        let default = crate::compositor::monitor_field_default("sdr_eotf").expect("a default");
        assert_eq!(sdr_eotf_index(default.as_str().expect("a string")), Some(0));
        assert_eq!(support_index(0), 0);
        assert_eq!(support_index(1), 1);
        assert_eq!(support_index(-1), 2);
        assert_eq!(support_index(7), 0, "anything else follows the EDID");
        // A card shows the stored value, else the output's, else HyperWM's default.
        assert_eq!(shown(Some(2), Some(3), 4), 2);
        assert_eq!(shown(None, Some(3), 4), 3);
        assert_eq!(shown::<i64>(None, None, 4), 4);
    }
}
