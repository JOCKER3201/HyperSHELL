// hyper-shell, no QML counterpart: rows several of the shell's pages share (idle times, the HDR settings of the video
// wallpaper and of the screen saver; docs/SETTINGS.md section 4.6.1).
//
// Owner: settings-pages-shell.

use crate::controls::{ControlKind, Unit};
use crate::page::{Condition, RowSpec};

/// The longest idle time the spin boxes take: a day, in seconds.
pub(super) const MAX_IDLE_SECONDS: f64 = 86_400.0;
/// What one step of an idle time's spin box is, in seconds.
pub(super) const IDLE_STEP_SECONDS: f64 = 30.0;

/// The labels of `org.hyperde.shell.HdrMode`'s nicks (docs/SHELL-P5.md section 5).
pub(super) const HDR_MODE_LABELS: [(&str, &str); 2] = [
    ("passthrough", "HDR passthrough"),
    ("tonemap", "Tone-map to SDR"),
];

/// The labels of `org.hyperde.shell.ToneMapping`'s nicks: mpv's curves by their usual names (docs/SHELL-P5.md
/// section 5).
pub(super) const TONE_MAPPING_LABELS: [(&str, &str); 10] = [
    ("auto", "Automatic"),
    ("spline", "Spline"),
    ("bt.2390", "BT.2390"),
    ("bt.2446a", "BT.2446a"),
    ("st2094-40", "ST 2094-40"),
    ("st2094-10", "ST 2094-10"),
    ("hable", "Hable"),
    ("mobius", "Möbius"),
    ("reinhard", "Reinhard"),
    ("clip", "Clip"),
];

/// A row of an idle time in seconds, 0 meaning the stage never comes.
pub(super) fn seconds(path: &'static str, title: &'static str) -> RowSpec {
    RowSpec::new(path, title).control(ControlKind::spin_box(
        0.0,
        MAX_IDLE_SECONDS,
        IDLE_STEP_SECONDS,
        Unit::Seconds,
    ))
}

/// The paths of the four HDR keys of one schema.
pub(super) struct HdrKeys {
    pub mode: &'static str,
    pub peak_nits: &'static str,
    pub tone_mapping: &'static str,
    pub peak_detection: &'static str,
}

/// The HDR rows of a schema: how HDR videos are shown, the peak brightness tone mapping aims at, the curve, and
/// whether it measures the frames. `enabled_when` greys them while a condition fails.
pub(super) fn hdr_rows(keys: &HdrKeys, enabled_when: Option<&Condition>) -> Vec<RowSpec> {
    let rows = vec![
        RowSpec::new(keys.mode, "HDR videos")
            .summary("Pass HDR on to an HDR display as it is, or map it into the display's range.")
            .labels(&HDR_MODE_LABELS),
        RowSpec::new(keys.peak_nits, "Peak brightness")
            .summary("The brightness in nits that HDR passthrough and tone mapping aim at.")
            .control(ControlKind::spin_box(
                100.0,
                10_000.0,
                100.0,
                Unit::Suffix("nits"),
            )),
        RowSpec::new(keys.tone_mapping, "Tone mapping curve")
            .summary("How bright HDR colours are squeezed into the display's range.")
            .labels(&TONE_MAPPING_LABELS),
        RowSpec::new(keys.peak_detection, "Measure peak brightness")
            .summary("Tone mapping follows the brightest part of each frame."),
    ];
    match enabled_when {
        Some(condition) => rows
            .into_iter()
            .map(|row| row.enabled_when(condition.clone()))
            .collect(),
        None => rows,
    }
}
