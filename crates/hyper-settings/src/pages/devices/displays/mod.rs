// hyper-shell, no QML counterpart: GNOME Settings' Displays on this desktop (docs/SETTINGS.md section 5.5): the page
// `displays/screens` (an arrangement view and a card per output with its HDR settings, HyperWM's HDR options for all
// displays, the HDR of the shell's video wallpaper and screen saver, the shell's per-output screen size and interface
// size) and its pure model. Every HDR setting of the desktop is on this page. Night Light is `night_light.rs`.
//
// Owner: settings-devices.

pub mod confirm;
pub mod hdr;
pub mod identify;
pub mod model;
pub mod outputs;
pub mod rules;
pub mod screen_size;

use super::options::MISC_VRR;
use crate::compositor::MONITORS_KEY;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const PAGE_ID: &str = "displays/screens";

/// The shell's interface size key.
pub const DISPLAY_SIZE: &str = "/org/hyperde/shell/display-size";

/// The page.
pub fn page() -> PageSpec {
    // The cards edit HyperWM's list of monitor rules (`aa{sv}`), which the helper stores and applies.
    let outputs = RowSpec::custom("displays/outputs", "Displays", &[MONITORS_KEY], outputs::build)
        .summary("Drag a display to place it next to the others. Changes of resolution, scale, orientation and position ask you to keep them.")
        .icon("monitor")
        .keywords(&[
            "resolution",
            "refresh rate",
            "scale",
            "rotation",
            "orientation",
            "arrangement",
            "mirror",
            "hdr",
            "10 bit",
            "variable refresh",
            "vrr",
            "monitor",
            "output",
            "colour preset",
            "sdr brightness",
            "sdr white",
            "luminance",
            "nits",
            "peak brightness",
            "edid",
        ]);
    PageSpec::new(PAGE_ID, "displays", "Displays", "monitor")
        .hint("Resolution, refresh rate, scale, HDR")
        .keywords(&[
            "displays",
            "screens",
            "monitors",
            "outputs",
            "hdr",
            "color management",
            "tone mapping",
        ])
        .section(SectionSpec::untitled(vec![outputs]))
        .section(hdr::general())
        .section(hdr::wallpaper())
        .section(hdr::screensaver())
        .section(SectionSpec::new(
            "Variable refresh rate",
            vec![
                RowSpec::compositor(&MISC_VRR, "Default for all displays")
                    .summary("Used by the displays whose own setting is Default.")
                    .icon("animation")
                    .labels(&[
                        ("off", "Off"),
                        ("on", "On"),
                        ("fullscreen", "Fullscreen only"),
                        ("fullscreen_game", "Fullscreen games"),
                    ]),
            ],
        ))
        .section(SectionSpec::new(
            "Size of the interface",
            vec![
                screen_size::row(),
                RowSpec::key(DISPLAY_SIZE, "Interface size")
                    .summary("Makes everything the shell draws larger or smaller.")
                    .icon("zoom_in")
                    .control(ControlKind::slider(0.5, 2.0, 0.05, Unit::Factor)),
            ],
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_places_the_monitor_list_every_hdr_key_the_vrr_default_and_the_shell_keys() {
        let page = page();
        assert_eq!(page.id, "displays/screens");
        assert_eq!(page.category, "displays");
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|k| k.path().to_owned())
            .collect();
        assert_eq!(
            keys,
            [
                "lists.monitors",
                "render.cm_enabled",
                "render.cm_auto_hdr",
                "render.cm_sdr_eotf",
                "render.cm_tonemap",
                "render.use_fp16",
                "render.fp16_sdr_tf",
                "render.direct_scanout",
                "render.non_shader_cm",
                "render.send_content_type",
                "quirks.prefer_hdr",
                "experimental.wp_cm_1_2",
                "/org/hyperde/shell/wallpaper-video/hdr-mode",
                "/org/hyperde/shell/wallpaper-video/hdr-peak-nits",
                "/org/hyperde/shell/wallpaper-video/tone-mapping",
                "/org/hyperde/shell/wallpaper-video/peak-detection",
                "/org/hyperde/shell/screensaver/hdr-mode",
                "/org/hyperde/shell/screensaver/hdr-peak-nits",
                "/org/hyperde/shell/screensaver/tone-mapping",
                "/org/hyperde/shell/screensaver/peak-detection",
                "misc.vrr",
                "/org/hyperde/shell/displays",
                "/org/hyperde/shell/display-size",
            ]
        );
        // The HDR group and the default variable refresh rate edit HyperWM's options through their descriptors.
        assert_eq!(page.compositor_options().len(), 12);
        let titles: Vec<Option<&str>> = page.sections.iter().map(|section| section.title).collect();
        assert_eq!(
            titles,
            [
                None,
                Some(hdr::GENERAL_TITLE),
                Some(hdr::WALLPAPER_TITLE),
                Some(hdr::SCREENSAVER_TITLE),
                Some("Variable refresh rate"),
                Some("Size of the interface")
            ]
        );
    }
}
