// hyper-shell, no QML counterpart: the Displays page's HDR settings that are not one display's own (docs/SETTINGS.md
// section 5.5): HyperWM's colour management and HDR options for every display, written to `hyperwm.lua` like the other
// compositor rows (their descriptors are `options::HDR`), and how the shell's video wallpaper and screen saver show HDR
// videos. A display's own HDR fields are rows of its card (`outputs.rs`). The rows show HyperWM's effective values:
// what a settings file sets, else HyperWM's live value, else the next value of the chain (HyperDE's packaged defaults,
// then the built-in ones); a reset removes the user's value and the next one of the chain shows.
//
// Owner: settings-devices.

use super::super::options;
use crate::controls::{ControlKind, SpecialValue, Unit};
use crate::data::KeyRef;
use crate::page::{Condition, RowSpec, SectionSpec};

/// The title of the section of HyperWM's HDR options for every display.
pub const GENERAL_TITLE: &str = "HDR on all displays";

/// The shell's peak brightness of 0, its default: the display's own peak.
pub const AUTOMATIC_PEAK: SpecialValue = SpecialValue {
    value: 0.0,
    label: "Automatic",
};

/// The labels of the options with the nicks `disable`, `enable` and `auto`.
const TRISTATE: &[(&str, &str)] = &[("disable", "Off"), ("enable", "On"), ("auto", "Automatic")];

/// The labels of `org.hyperde.shell.HdrMode`'s nicks (docs/SHELL-P5.md section 5).
pub const HDR_MODE_LABELS: [(&str, &str); 2] = [
    ("passthrough", "HDR passthrough"),
    ("tonemap", "Tone-map to SDR"),
];

/// The labels of `org.hyperde.shell.ToneMapping`'s nicks: mpv's curves by their usual names (docs/SHELL-P5.md
/// section 5).
pub const TONE_MAPPING_LABELS: [(&str, &str); 10] = [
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

/// The rows that need HyperWM's colour management wait for it.
fn colour() -> Condition {
    Condition::True(KeyRef::new(options::RENDER_CM_ENABLED.key))
}

/// HyperWM's HDR and colour management options for every display.
pub fn general() -> SectionSpec {
    SectionSpec::new(
        GENERAL_TITLE,
        vec![
            RowSpec::compositor(&options::RENDER_CM_ENABLED, "Colour management")
                .summary("HyperWM's colour pipelines, which HDR needs. A change takes full effect after HyperWM restarts.")
                .icon("palette"),
            RowSpec::compositor(&options::RENDER_CM_AUTO_HDR, "Switch to HDR automatically")
                .summary("Use an HDR mode while a fullscreen app shows HDR content.")
                .icon("hdr_auto")
                .labels(&[
                    ("disable", "Never"),
                    ("hdr", "Use HDR"),
                    ("hdredid", "Use HDR with the display's own primaries"),
                ])
                .enabled_when(colour()),
            RowSpec::compositor(&options::RENDER_CM_SDR_EOTF, "Transfer function for SDR")
                .summary("How SDR apps are decoded. A display whose SDR transfer function is Same as all displays uses it too.")
                .icon("gradient")
                .control(ControlKind::dropdown(&[
                    ("default", "Default"),
                    ("auto", "Automatic"),
                    ("srgb", "sRGB"),
                    ("gamma22", "Gamma 2.2"),
                    ("gamma22force", "Gamma 2.2, forced"),
                ]))
                .enabled_when(colour()),
            RowSpec::compositor(&options::RENDER_CM_TONEMAP, "Tone mapping of HDR content")
                .summary("How HDR content brighter than the display is fitted to it, for apps without a rule of their own and for the shell.")
                .icon("tonality")
                .labels(&[
                    ("off", "Off"),
                    ("on", "Reinhard curve"),
                    ("clamp", "Clip at the display's peak"),
                    ("limited", "Knee curve"),
                    ("bt2390", "BT.2390, exact up to a knee"),
                ])
                .enabled_when(colour()),
            RowSpec::compositor(&options::RENDER_USE_FP16, "16-bit floating point buffer")
                .summary("Render in a buffer of higher precision (experimental).")
                .icon("memory")
                .labels(TRISTATE),
            RowSpec::compositor(&options::RENDER_FP16_SDR_TF, "Transfer function in that buffer")
                .summary("How SDR content is kept in the 16-bit buffer.")
                .icon("linear_scale")
                .labels(&[("monitor", "The display's"), ("linear", "Linear")]),
            RowSpec::compositor(&options::RENDER_DIRECT_SCANOUT, "Direct scanout")
                .summary("Send a fullscreen app's frames to the display without compositing them.")
                .icon("fullscreen")
                .labels(TRISTATE),
            RowSpec::compositor(&options::RENDER_NON_SHADER_CM, "Colour management without shaders")
                .summary("Do colour management in the display hardware where it can.")
                .icon("developer_board")
                .labels(&[
                    ("disable", "Never"),
                    ("always", "Always"),
                    ("ondemand", "When needed"),
                    ("ignore", "Ignore"),
                ])
                .enabled_when(colour()),
            RowSpec::compositor(&options::RENDER_SEND_CONTENT_TYPE, "Report content type")
                .summary("Tell the display what is shown so that it can switch its picture mode.")
                .icon("tv"),
            RowSpec::compositor(&options::QUIRKS_PREFER_HDR, "Prefer HDR")
                .summary("Tell apps that HDR is preferred: the colour description they are offered is an HDR one.")
                .icon("hdr_on")
                .labels(&[
                    ("disable", "No"),
                    ("enable", "Yes"),
                    ("gamescope_only", "Only for Gamescope"),
                ]),
            RowSpec::compositor(&options::EXPERIMENTAL_WP_CM_1_2, "Colour management protocol, version 2")
                .summary("Offer version 2 of the colour management protocol to apps.")
                .icon("api"),
        ],
    )
}

/// The paths of the four HDR keys of one of the shell's video players.
struct VideoKeys {
    mode: &'static str,
    peak_nits: &'static str,
    tone_mapping: &'static str,
    peak_detection: &'static str,
}

/// The HDR rows of one of the shell's video players: how it shows HDR videos, the peak brightness tone mapping aims
/// at (a logarithmic slider from 100 to 10000 nits, Automatic below it: the display's own peak), the curve, and
/// whether it measures the frames.
fn video(title: &'static str, keys: &VideoKeys) -> SectionSpec {
    SectionSpec::new(
        title,
        vec![
            RowSpec::key(keys.mode, "HDR mode")
                .summary("Pass HDR on to an HDR display as it is, or map it into the display's range.")
                .icon("movie")
                .labels(&HDR_MODE_LABELS)
                .keywords(&["hdr", "high dynamic range"]),
            RowSpec::key(keys.peak_nits, "Peak brightness")
                .summary("The brightness in nits that HDR passthrough and tone mapping aim at; Automatic takes the display's own.")
                .icon("brightness_high")
                .control(ControlKind::log_slider(
                    100.0,
                    10_000.0,
                    1.0,
                    Unit::Suffix("nits"),
                    Some(AUTOMATIC_PEAK),
                )),
            RowSpec::key(keys.tone_mapping, "Tone mapping")
                .summary("How bright HDR colours are squeezed into the display's range.")
                .icon("tonality")
                .labels(&TONE_MAPPING_LABELS),
            RowSpec::key(keys.peak_detection, "Peak detection")
                .summary("Tone mapping follows the brightest part of each frame.")
                .icon("center_focus_strong"),
        ],
    )
}

/// The title of the video wallpaper's HDR section.
pub const WALLPAPER_TITLE: &str = "HDR of the video wallpaper";
/// The title of the screen saver's HDR section.
pub const SCREENSAVER_TITLE: &str = "HDR of the screen saver";

/// How the shell's video wallpaper shows HDR videos (it plays while it is turned on under Appearance › Wallpaper).
pub fn wallpaper() -> SectionSpec {
    video(
        WALLPAPER_TITLE,
        &VideoKeys {
            mode: "/org/hyperde/shell/wallpaper-video/hdr-mode",
            peak_nits: "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
            tone_mapping: "/org/hyperde/shell/wallpaper-video/tone-mapping",
            peak_detection: "/org/hyperde/shell/wallpaper-video/peak-detection",
        },
    )
}

/// How the shell's screen saver shows HDR videos.
pub fn screensaver() -> SectionSpec {
    video(
        SCREENSAVER_TITLE,
        &VideoKeys {
            mode: "/org/hyperde/shell/screensaver/hdr-mode",
            peak_nits: "/org/hyperde/shell/screensaver/hdr-peak-nits",
            tone_mapping: "/org/hyperde/shell/screensaver/tone-mapping",
            peak_detection: "/org/hyperde/shell/screensaver/peak-detection",
        },
    )
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::controls::NumberParams;
    use crate::data::{KeyInfo, KeyKind};
    use crate::frame::overlay::OverlayKind;
    use crate::page::{Binding, ControlSpec};
    use crate::pages::devices::testkit::Harness;
    use crate::testing;

    /// The rows of the three HDR sections.
    fn rows() -> Vec<RowSpec> {
        [general(), wallpaper(), screensaver()]
            .into_iter()
            .flat_map(|section| section.rows)
            .collect()
    }

    /// A valid value of the key that differs from its default.
    fn other_value(info: &KeyInfo) -> Variant {
        match &info.kind {
            KeyKind::Bool => Variant::Boolean(info.default.as_bool() != Some(true)),
            KeyKind::Enum { nicks } => Variant::String(
                nicks
                    .iter()
                    .find(|nick| Some(nick.as_str()) != info.default.as_str())
                    .expect("two nicks")
                    .clone(),
            ),
            KeyKind::String => Variant::String("gamma22".to_owned()),
            KeyKind::Integer { .. } => {
                crate::controls::number_variant(info, 2500.0).expect("an integer key")
            }
            other => panic!("{}: no sample for {other:?}", info.key.path()),
        }
    }

    #[test]
    fn the_general_group_edits_hyperwms_hdr_options_through_their_descriptors_in_order() {
        let section = general();
        assert_eq!(section.title, Some(GENERAL_TITLE));
        let ids: Vec<&str> = section.rows.iter().map(|row| row.id.as_str()).collect();
        let expected: Vec<&str> = options::HDR.iter().map(|option| option.key).collect();
        assert_eq!(ids, expected);
        for row in &section.rows {
            assert!(matches!(row.binding, Binding::Compositor(_)), "{}", row.id);
            assert!(row.icon.is_some() && row.summary.is_some(), "{}", row.id);
        }
        // The rows that need colour management wait for it, and its own row says that a change needs a restart.
        let waiting: Vec<&str> = section
            .rows
            .iter()
            .filter(|row| row.enabled_when == Some(colour()))
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(
            waiting,
            [
                "render.cm_auto_hdr",
                "render.cm_sdr_eotf",
                "render.cm_tonemap",
                "render.non_shader_cm"
            ]
        );
        assert!(
            section.rows[0]
                .summary
                .is_some_and(|summary| summary.contains("restart"))
        );
    }

    #[test]
    fn every_choice_of_the_hdr_rows_has_a_label_and_the_sdr_transfer_function_hyperwms_names() {
        let model = testing::model();
        for row in rows() {
            let key = row.placed_keys()[0].clone();
            let info = model.key(&key).expect("the key is in the model");
            if let KeyKind::Enum { nicks } = &info.kind {
                for nick in nicks {
                    assert!(
                        row.labels.iter().any(|(known, _)| known == nick),
                        "{}: no label for {nick}",
                        row.id
                    );
                }
            }
        }
        // `render:cm_sdr_eotf` is a string without fixed choices in HyperWM's table; its dropdown offers the names
        // HyperWM reads (crates/compositor/src/helpers/transfer_function.rs).
        let eotf = general()
            .rows
            .into_iter()
            .find(|row| row.id == options::RENDER_CM_SDR_EOTF.key)
            .expect("the row");
        let ControlSpec::Kind(ControlKind::Dropdown { options }) = eotf.control else {
            panic!("a dropdown");
        };
        let values: Vec<&str> = options
            .iter()
            .filter_map(|option| option.value.as_str())
            .collect();
        assert_eq!(
            values,
            ["default", "auto", "srgb", "gamma22", "gamma22force"]
        );
    }

    #[test]
    fn the_video_sections_place_the_shells_eight_hdr_keys_without_waiting_for_the_players() {
        let keys: Vec<String> = [wallpaper(), screensaver()]
            .iter()
            .flat_map(|section| section.rows.iter().flat_map(RowSpec::placed_keys))
            .map(|key| key.path().to_owned())
            .collect();
        assert_eq!(
            keys,
            [
                "/org/hyperde/shell/wallpaper-video/hdr-mode",
                "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
                "/org/hyperde/shell/wallpaper-video/tone-mapping",
                "/org/hyperde/shell/wallpaper-video/peak-detection",
                "/org/hyperde/shell/screensaver/hdr-mode",
                "/org/hyperde/shell/screensaver/hdr-peak-nits",
                "/org/hyperde/shell/screensaver/tone-mapping",
                "/org/hyperde/shell/screensaver/peak-detection",
            ]
        );
        // Their players' switches are on other pages: these rows take input whether the players run or not.
        for section in [wallpaper(), screensaver()] {
            for row in &section.rows {
                assert!(row.enabled_when.is_none(), "{}", row.id);
            }
            // The peak brightness in nits: a logarithmic slider from 100 to 10000, Automatic below it.
            assert_eq!(
                section.rows[1].control,
                ControlSpec::Kind(ControlKind::LogSlider {
                    params: NumberParams {
                        min: 100.0,
                        max: 10_000.0,
                        step: 1.0,
                        decimals: 0,
                        integer: true,
                        unit: Unit::Suffix("nits"),
                    },
                    special: Some(AUTOMATIC_PEAK),
                })
            );
        }
        // Automatic writes the shell's 0, its default: the display's own peak.
        let model = testing::model();
        let peak = model
            .key(&KeyRef::new(
                "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
            ))
            .expect("the key");
        assert_eq!(peak.default, Variant::Uint32(AUTOMATIC_PEAK.value as u32));
    }

    #[test]
    fn the_hdr_rows_of_the_page_show_their_keys_and_follow_them() {
        let harness = Harness::with_window("settings-devices-hdr-rows", &[], 900.0, 2400.0);
        let view = harness.mount(&super::super::page());
        let model = harness.context.store.model().clone();
        for row in rows() {
            let shown = view
                .row(&row.id)
                .unwrap_or_else(|| panic!("{} is built", row.id));
            let key = row.placed_keys()[0].clone();
            let info = model.key(&key).expect("the key is in the model");
            let value = harness.context.store.value(&key).expect("a value");
            let before = shown.report()["text"].clone();
            value
                .set(other_value(info))
                .unwrap_or_else(|error| panic!("{}: {error}", row.id));
            assert_ne!(shown.report()["text"], before, "{}", row.id);
            value.reset().expect("reset");
            assert_eq!(shown.report()["text"], before, "{}", row.id);
        }
    }

    #[test]
    fn the_video_hdr_rows_of_both_players_write_their_keys() {
        let harness = Harness::with_window("settings-devices-video-hdr", &[], 900.0, 2400.0);
        let view = harness.mount(&super::super::page());
        let stored = |path: &str| {
            harness
                .context
                .store
                .value(&KeyRef::owned(path.to_owned()))
                .expect("the key")
                .get()
        };
        for schema in ["wallpaper-video", "screensaver"] {
            let path = |name: &str| format!("/org/hyperde/shell/{schema}/{name}");
            let pick = |row: &str, labels: &[&str], label: &str| {
                harness.tap_part(&view, row, "dropdown");
                assert_eq!(harness.context.overlay.kind(), OverlayKind::Menu, "{row}");
                let shown: Vec<String> = harness
                    .context
                    .overlay
                    .entries()
                    .into_iter()
                    .map(|(label, _)| label)
                    .collect();
                assert_eq!(shown, labels, "{row}");
                assert!(harness.context.overlay.activate(label), "{row}: {label}");
                harness.frame(50);
            };
            pick(
                &path("hdr-mode"),
                &["HDR passthrough", "Tone-map to SDR"],
                "Tone-map to SDR",
            );
            assert_eq!(
                stored(&path("hdr-mode")),
                Variant::String("tonemap".to_owned())
            );
            let curves: Vec<&str> = TONE_MAPPING_LABELS
                .iter()
                .map(|(_, label)| *label)
                .collect();
            pick(&path("tone-mapping"), &curves, "BT.2390");
            assert_eq!(
                stored(&path("tone-mapping")),
                Variant::String("bt.2390".to_owned())
            );
            // The peak brightness: Automatic (0) by default; a number typed into the field is written as it is.
            let row = view.row(&path("hdr-peak-nits")).expect("the row");
            assert_eq!(row.report()["text"], "Automatic");
            view.reveal(&path("hdr-peak-nits"), false);
            harness.frame(100);
            let field = row
                .control()
                .expect("a control")
                .parts()
                .into_iter()
                .find(|(name, _)| *name == "field")
                .expect("the field")
                .1;
            harness.type_into(&field, "1200");
            assert_eq!(stored(&path("hdr-peak-nits")), Variant::Uint32(1200));
            assert_eq!(row.report()["text"], "1200 nits");
            harness.type_into(&field, "Automatic");
            assert_eq!(stored(&path("hdr-peak-nits")), Variant::Uint32(0));
            // Peak detection is a switch.
            let detection = view.row(&path("peak-detection")).expect("the row");
            let on = stored(&path("peak-detection"));
            detection.control().expect("a toggle").activate();
            assert_ne!(stored(&path("peak-detection")), on);
        }
    }
}
