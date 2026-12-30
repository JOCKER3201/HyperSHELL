// hyper-shell, no QML counterpart: the compositor options the GNOME-like device pages edit (docs/SETTINGS.md section
// 8.2), transcribed from HyperWM's option table (`hyperwm_config::values::all_config_values`, as data/hyperwm.rs
// reads it: the key's path, type, default, range or choices, and the "Option:" line of its description). The 39th key
// of section 8.2, HyperWM's list of monitor rules, is `compositor::MONITORS_KEY`.
//
// Owner: settings-devices (written in the contract phase; a unit test compares every descriptor with HyperWM's option
// table).

use crate::compositor::CompositorOption;

/// `input:kb_layout`.
pub const INPUT_KB_LAYOUT: CompositorOption =
    CompositorOption::new("input:kb_layout", "input.kb_layout", "s", "'us'");

/// `input:kb_variant`.
pub const INPUT_KB_VARIANT: CompositorOption =
    CompositorOption::new("input:kb_variant", "input.kb_variant", "s", "'[[EMPTY]]'");

/// `input:kb_options`.
pub const INPUT_KB_OPTIONS: CompositorOption =
    CompositorOption::new("input:kb_options", "input.kb_options", "s", "'[[EMPTY]]'");

/// `input:repeat_rate`.
pub const INPUT_REPEAT_RATE: CompositorOption =
    CompositorOption::new("input:repeat_rate", "input.repeat_rate", "x", "25").range("0", "200");

/// `input:repeat_delay`.
pub const INPUT_REPEAT_DELAY: CompositorOption =
    CompositorOption::new("input:repeat_delay", "input.repeat_delay", "x", "600")
        .range("0", "2000");

/// `input:numlock_by_default`.
pub const INPUT_NUMLOCK_BY_DEFAULT: CompositorOption = CompositorOption::new(
    "input:numlock_by_default",
    "input.numlock_by_default",
    "b",
    "false",
);

/// `input:sensitivity`.
pub const INPUT_SENSITIVITY: CompositorOption =
    CompositorOption::new("input:sensitivity", "input.sensitivity", "d", "0.0")
        .range("-1.0", "1.0");

/// `input:accel_profile`.
pub const INPUT_ACCEL_PROFILE: CompositorOption = CompositorOption::new(
    "input:accel_profile",
    "input.accel_profile",
    "s",
    "'[[EMPTY]]'",
);

/// `input:left_handed`.
pub const INPUT_LEFT_HANDED: CompositorOption =
    CompositorOption::new("input:left_handed", "input.left_handed", "b", "false");

/// `input:natural_scroll`.
pub const INPUT_NATURAL_SCROLL: CompositorOption =
    CompositorOption::new("input:natural_scroll", "input.natural_scroll", "b", "false");

/// `input:scroll_factor`.
pub const INPUT_SCROLL_FACTOR: CompositorOption =
    CompositorOption::new("input:scroll_factor", "input.scroll_factor", "d", "1.0")
        .range("0.0", "100.0");

/// `input:scroll_method`.
pub const INPUT_SCROLL_METHOD: CompositorOption = CompositorOption::new(
    "input:scroll_method",
    "input.scroll_method",
    "s",
    "'[[EMPTY]]'",
)
.choices(&["[[EMPTY]]", "2fg", "edge", "on_button_down", "no_scroll"]);

/// `input:touchpad:disable_while_typing`.
pub const INPUT_TOUCHPAD_DISABLE_WHILE_TYPING: CompositorOption = CompositorOption::new(
    "input:touchpad:disable_while_typing",
    "input.touchpad.disable_while_typing",
    "b",
    "true",
);

/// `input:touchpad:natural_scroll`.
pub const INPUT_TOUCHPAD_NATURAL_SCROLL: CompositorOption = CompositorOption::new(
    "input:touchpad:natural_scroll",
    "input.touchpad.natural_scroll",
    "b",
    "false",
);

/// `input:touchpad:scroll_factor`.
pub const INPUT_TOUCHPAD_SCROLL_FACTOR: CompositorOption = CompositorOption::new(
    "input:touchpad:scroll_factor",
    "input.touchpad.scroll_factor",
    "d",
    "1.0",
)
.range("0.0", "100.0");

/// `input:touchpad:middle_button_emulation`.
pub const INPUT_TOUCHPAD_MIDDLE_BUTTON_EMULATION: CompositorOption = CompositorOption::new(
    "input:touchpad:middle_button_emulation",
    "input.touchpad.middle_button_emulation",
    "b",
    "false",
);

/// `input:touchpad:tap_button_map`.
pub const INPUT_TOUCHPAD_TAP_BUTTON_MAP: CompositorOption = CompositorOption::new(
    "input:touchpad:tap_button_map",
    "input.touchpad.tap_button_map",
    "s",
    "'[[EMPTY]]'",
)
.choices(&["[[EMPTY]]", "lrm", "lmr"]);

/// `input:touchpad:clickfinger_behavior`.
pub const INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR: CompositorOption = CompositorOption::new(
    "input:touchpad:clickfinger_behavior",
    "input.touchpad.clickfinger_behavior",
    "b",
    "false",
);

/// `input:touchpad:tap-to-click`.
pub const INPUT_TOUCHPAD_TAP_TO_CLICK: CompositorOption = CompositorOption::new(
    "input:touchpad:tap-to-click",
    "input.touchpad.tap-to-click",
    "b",
    "true",
);

/// `input:touchpad:drag_lock`.
pub const INPUT_TOUCHPAD_DRAG_LOCK: CompositorOption = CompositorOption::new(
    "input:touchpad:drag_lock",
    "input.touchpad.drag_lock",
    "x",
    "0",
)
.range("0", "2");

/// `input:touchpad:tap-and-drag`.
pub const INPUT_TOUCHPAD_TAP_AND_DRAG: CompositorOption = CompositorOption::new(
    "input:touchpad:tap-and-drag",
    "input.touchpad.tap-and-drag",
    "b",
    "true",
);

/// `animations:enabled`.
pub const ANIMATIONS_ENABLED: CompositorOption =
    CompositorOption::new("animations:enabled", "animations.enabled", "b", "true");

/// `cursor:zoom_factor`.
pub const CURSOR_ZOOM_FACTOR: CompositorOption =
    CompositorOption::new("cursor:zoom_factor", "cursor.zoom_factor", "d", "1.0")
        .range("1.0", "10.0");

/// `cursor:zoom_rigid`.
pub const CURSOR_ZOOM_RIGID: CompositorOption =
    CompositorOption::new("cursor:zoom_rigid", "cursor.zoom_rigid", "b", "false");

/// `cursor:hide_on_key_press`.
pub const CURSOR_HIDE_ON_KEY_PRESS: CompositorOption = CompositorOption::new(
    "cursor:hide_on_key_press",
    "cursor.hide_on_key_press",
    "b",
    "false",
);

/// `misc:vrr`.
pub const MISC_VRR: CompositorOption = CompositorOption::new("misc:vrr", "misc.vrr", "s", "'off'")
    .choices(&["off", "on", "fullscreen", "fullscreen_game"]);

/// `desktop:power_button`: what the power button does (the Power page).
pub const DESKTOP_POWER_BUTTON: CompositorOption = CompositorOption::new(
    "desktop:power_button",
    "desktop.power_button",
    "s",
    "'auto'",
)
.choices(&["auto", "suspend", "logind"]);

/// `render:cm_enabled`: HyperWM's colour management pipelines (a change takes full effect at HyperWM's next start).
pub const RENDER_CM_ENABLED: CompositorOption =
    CompositorOption::new("render:cm_enabled", "render.cm_enabled", "b", "true");

/// `render:cm_auto_hdr`: an output switches to HDR while a fullscreen window shows HDR content.
pub const RENDER_CM_AUTO_HDR: CompositorOption =
    CompositorOption::new("render:cm_auto_hdr", "render.cm_auto_hdr", "s", "'hdr'")
        .choices(&["disable", "hdr", "hdredid"]);

/// `render:cm_sdr_eotf`: the transfer function SDR windows are decoded with (a string without fixed choices in
/// HyperWM's table; it reads `default`, `auto`, `srgb`, `gamma22` and `gamma22force`).
pub const RENDER_CM_SDR_EOTF: CompositorOption =
    CompositorOption::new("render:cm_sdr_eotf", "render.cm_sdr_eotf", "s", "'default'");

/// `render:cm_tonemap`: the tone mapping of HDR content brighter than its output.
pub const RENDER_CM_TONEMAP: CompositorOption =
    CompositorOption::new("render:cm_tonemap", "render.cm_tonemap", "s", "'bt2390'")
        .choices(&["off", "on", "clamp", "limited", "bt2390"]);

/// `render:use_fp16`: the 16-bit floating point work buffer.
pub const RENDER_USE_FP16: CompositorOption =
    CompositorOption::new("render:use_fp16", "render.use_fp16", "s", "'auto'")
        .choices(&["disable", "enable", "auto"]);

/// `render:fp16_sdr_tf`: the transfer function of SDR content in the 16-bit work buffer.
pub const RENDER_FP16_SDR_TF: CompositorOption =
    CompositorOption::new("render:fp16_sdr_tf", "render.fp16_sdr_tf", "s", "'monitor'")
        .choices(&["monitor", "linear"]);

/// `render:direct_scanout`: a fullscreen window's buffers go to the output without compositing.
pub const RENDER_DIRECT_SCANOUT: CompositorOption = CompositorOption::new(
    "render:direct_scanout",
    "render.direct_scanout",
    "s",
    "'disable'",
)
.choices(&["disable", "enable", "auto"]);

/// `render:non_shader_cm`: colour management in the display hardware instead of shaders.
pub const RENDER_NON_SHADER_CM: CompositorOption = CompositorOption::new(
    "render:non_shader_cm",
    "render.non_shader_cm",
    "s",
    "'ignore'",
)
.choices(&["disable", "always", "ondemand", "ignore"]);

/// `render:send_content_type`: outputs are told what kind of content they show.
pub const RENDER_SEND_CONTENT_TYPE: CompositorOption = CompositorOption::new(
    "render:send_content_type",
    "render.send_content_type",
    "b",
    "true",
);

/// `quirks:prefer_hdr`: HyperWM offers HDR to clients that can use it.
pub const QUIRKS_PREFER_HDR: CompositorOption =
    CompositorOption::new("quirks:prefer_hdr", "quirks.prefer_hdr", "s", "'disable'").choices(&[
        "disable",
        "enable",
        "gamescope_only",
    ]);

/// `experimental:wp_cm_1_2`: version 2 of the colour management protocol.
pub const EXPERIMENTAL_WP_CM_1_2: CompositorOption = CompositorOption::new(
    "experimental:wp_cm_1_2",
    "experimental.wp_cm_1_2",
    "b",
    "true",
);

/// The descriptors of the Displays page's HDR group, in its order.
pub const HDR: [&CompositorOption; 11] = [
    &RENDER_CM_ENABLED,
    &RENDER_CM_AUTO_HDR,
    &RENDER_CM_SDR_EOTF,
    &RENDER_CM_TONEMAP,
    &RENDER_USE_FP16,
    &RENDER_FP16_SDR_TF,
    &RENDER_DIRECT_SCANOUT,
    &RENDER_NON_SHADER_CM,
    &RENDER_SEND_CONTENT_TYPE,
    &QUIRKS_PREFER_HDR,
    &EXPERIMENTAL_WP_CM_1_2,
];

/// Every descriptor of section 8.2, in its order.
pub const ALL: [&CompositorOption; 38] = [
    &INPUT_KB_LAYOUT,
    &INPUT_KB_VARIANT,
    &INPUT_KB_OPTIONS,
    &INPUT_REPEAT_RATE,
    &INPUT_REPEAT_DELAY,
    &INPUT_NUMLOCK_BY_DEFAULT,
    &INPUT_SENSITIVITY,
    &INPUT_ACCEL_PROFILE,
    &INPUT_LEFT_HANDED,
    &INPUT_NATURAL_SCROLL,
    &INPUT_SCROLL_FACTOR,
    &INPUT_SCROLL_METHOD,
    &INPUT_TOUCHPAD_DISABLE_WHILE_TYPING,
    &INPUT_TOUCHPAD_NATURAL_SCROLL,
    &INPUT_TOUCHPAD_SCROLL_FACTOR,
    &INPUT_TOUCHPAD_MIDDLE_BUTTON_EMULATION,
    &INPUT_TOUCHPAD_TAP_BUTTON_MAP,
    &INPUT_TOUCHPAD_CLICKFINGER_BEHAVIOR,
    &INPUT_TOUCHPAD_TAP_TO_CLICK,
    &INPUT_TOUCHPAD_DRAG_LOCK,
    &INPUT_TOUCHPAD_TAP_AND_DRAG,
    &ANIMATIONS_ENABLED,
    &CURSOR_ZOOM_FACTOR,
    &CURSOR_ZOOM_RIGID,
    &CURSOR_HIDE_ON_KEY_PRESS,
    &MISC_VRR,
    &DESKTOP_POWER_BUTTON,
    &RENDER_CM_ENABLED,
    &RENDER_CM_AUTO_HDR,
    &RENDER_CM_SDR_EOTF,
    &RENDER_CM_TONEMAP,
    &RENDER_USE_FP16,
    &RENDER_FP16_SDR_TF,
    &RENDER_DIRECT_SCANOUT,
    &RENDER_NON_SHADER_CM,
    &RENDER_SEND_CONTENT_TYPE,
    &QUIRKS_PREFER_HDR,
    &EXPERIMENTAL_WP_CM_1_2,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::KeyKind;

    /// The first line of a key's description as the model words it: `Option: input:kb_layout`.
    fn option_line(option: &CompositorOption) -> String {
        format!("Option: {}", option.option)
    }

    #[test]
    fn every_descriptor_matches_hyperwms_schema() {
        let model = crate::testing::model();
        for option in ALL {
            let info = model
                .key(&option.key_ref())
                .unwrap_or_else(|| panic!("{} is not in HyperWM's option table", option.key));
            // The type: enum keys are strings in the model, as in the descriptor.
            assert_eq!(
                info.value_type.as_str(),
                option.value_type,
                "{}: type",
                option.key
            );
            assert_eq!(
                info.print(&info.default),
                option.default,
                "{}: default",
                option.key
            );
            match (&info.range, option.min, option.max) {
                (Some((min, max)), Some(descriptor_min), Some(descriptor_max)) => {
                    assert_eq!(info.print(min), descriptor_min, "{}: minimum", option.key);
                    assert_eq!(info.print(max), descriptor_max, "{}: maximum", option.key);
                }
                (None, None, None) => {}
                other => panic!("{}: range differs: {other:?}", option.key),
            }
            assert_eq!(
                info.choices,
                option
                    .choices
                    .iter()
                    .map(|c| (*c).to_owned())
                    .collect::<Vec<_>>(),
                "{}: choices",
                option.key
            );
            assert!(
                info.description.lines().next() == Some(option_line(option).as_str()),
                "{}: its description starts with `{}`, not {:?}",
                option.key,
                option_line(option),
                info.description.lines().next()
            );
        }
    }

    #[test]
    fn the_descriptors_are_unique_and_under_hyperwms_path() {
        assert_eq!(ALL.len(), 38);
        let mut keys: Vec<&str> = ALL.iter().map(|option| option.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 38);
        let mut names: Vec<&str> = ALL.iter().map(|option| option.option).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 38);
        // The HDR group's are the last eleven of section 8.2's.
        assert_eq!(&ALL[ALL.len() - HDR.len()..], &HDR[..]);
        for option in ALL {
            assert!(
                crate::data::hyperwm::option(option.key).is_some(),
                "{}",
                option.key
            );
        }
    }

    #[test]
    fn enumerations_list_their_nicks_in_the_models_order() {
        // A live value of an enumeration comes from HyperWM as its number, the nick at that place
        // (`compositor::live_value`), so the order is HyperWM's.
        let model = crate::testing::model();
        for option in ALL.iter().filter(|option| !option.choices.is_empty()) {
            let info = model.key(&option.key_ref()).expect("in the model");
            assert!(
                matches!(&info.kind, KeyKind::Enum { nicks } if nicks == option.choices),
                "{}: {:?}",
                option.key,
                info.kind
            );
        }
    }

    #[test]
    fn the_hdr_enumerations_are_read_from_hyperwms_numbers_in_its_order() {
        use hypertk_svc_hyperwm::{OptionData, OptionValue};
        let live = |option: &CompositorOption, number: i64| {
            crate::compositor::live_value(
                option,
                &OptionValue {
                    option: option.option.to_owned(),
                    value: OptionData::Int(number),
                    set: true,
                },
            )
        };
        // HyperWM's option maps: off 0, on 1, clamp 2, limited 3, bt2390 4; disable 0, always 1, ondemand 2, ignore 3.
        assert_eq!(
            live(&RENDER_CM_TONEMAP, 4),
            Some(hypertk::dconf::Variant::String("bt2390".into()))
        );
        assert_eq!(
            live(&RENDER_NON_SHADER_CM, 2),
            Some(hypertk::dconf::Variant::String("ondemand".into()))
        );
        assert_eq!(
            live(&RENDER_CM_AUTO_HDR, 2),
            Some(hypertk::dconf::Variant::String("hdredid".into()))
        );
        assert_eq!(
            live(&RENDER_FP16_SDR_TF, 1),
            Some(hypertk::dconf::Variant::String("linear".into()))
        );
        assert_eq!(live(&QUIRKS_PREFER_HDR, 3), None);
    }
}
