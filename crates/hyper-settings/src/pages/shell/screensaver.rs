// hyper-shell, no QML counterpart: the page "Screen saver" (the screen saver's video, when it starts, which displays it covers and how it shows HDR; docs/SETTINGS.md section 4.6 and 4.6.1).
//
// Owner: settings-pages-shell.

use super::common::{HdrKeys, hdr_rows, seconds};
use crate::controls::ControlKind;
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "shell/screensaver";

/// The key that makes the screen saver's own settings apply.
const MANUAL_CONTROL: KeyRef = KeyRef::new("/org/hyperde/shell/screensaver/manual-control");

/// The page.
pub fn page() -> PageSpec {
    let manual = Condition::True(MANUAL_CONTROL);
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Screen saver",
        summary: "Video, timing, displays, HDR",
        icon: "screensaver",
        keywords: &["screensaver", "idle", "video", "slideshow", "blank"],
        sections: vec![
            SectionSpec::new(
                "Screen saver",
                vec![
                    RowSpec::new("/org/hyperde/shell/screensaver/enabled", "Show the screen saver")
                        .summary("Turned off, neither idle time nor a request brings it up."),
                    RowSpec::new("/org/hyperde/shell/screensaver/video", "Video file")
                        .summary("The absolute path of the video it plays; the screen saver shows a notice while there is none.")
                        .control(ControlKind::Text {
                            placeholder: "Absolute path of a video".to_owned(),
                        }),
                ],
            ),
            SectionSpec::new(
                "Start after",
                vec![
                    seconds("/org/hyperde/shell/idle/screensaver-ac", "On AC power")
                        .summary("Starts after this much time without input; 0 never starts it."),
                    seconds("/org/hyperde/shell/idle/screensaver-battery", "On battery")
                        .summary("Starts after this much time without input; 0 never starts it."),
                ],
            ),
            SectionSpec::new(
                "Screens and activity",
                vec![
                    RowSpec::new("/org/hyperde/shell/screensaver/manual-control", "Choose screens and activity")
                        .summary("Off, the screen saver covers every display, gamepads count as activity and fullscreen windows hold it back. On, the choices below apply."),
                    RowSpec::new("/org/hyperde/shell/screensaver/outputs", "Displays")
                        .summary("The displays it covers, by output name; none listed means all of them.")
                        .enabled_when(manual.clone()),
                    RowSpec::new("/org/hyperde/shell/screensaver/wait-for-fullscreen", "Wait for fullscreen windows")
                        .summary("While a covered display shows a fullscreen window, the screen saver waits until it is gone.")
                        .enabled_when(manual.clone()),
                    RowSpec::new("/org/hyperde/shell/screensaver/gamepad-activity", "Gamepads count as activity")
                        .summary("Input from a gamepad resets the idle time and dismisses the screen saver.")
                        .enabled_when(manual),
                ],
            ),
            SectionSpec::new(
                "HDR",
                hdr_rows(
                    &HdrKeys {
                        mode: "/org/hyperde/shell/screensaver/hdr-mode",
                        peak_nits: "/org/hyperde/shell/screensaver/hdr-peak-nits",
                        tone_mapping: "/org/hyperde/shell/screensaver/tone-mapping",
                        peak_detection: "/org/hyperde/shell/screensaver/peak-detection",
                    },
                    None,
                ),
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::pages::shell::widgets::testing::{get, mount, now, part, row_control, set, tap};
    use crate::testing;

    const MANUAL: &str = "/org/hyperde/shell/screensaver/manual-control";

    #[test]
    fn the_manual_choices_wait_for_manual_control() {
        let (window, context) = testing::context(700.0, 700.0);
        let page = page();
        let manual = row_control(&context, &page, MANUAL);
        mount(&window, &manual, None);
        let rows: Vec<_> = [
            "/org/hyperde/shell/screensaver/outputs",
            "/org/hyperde/shell/screensaver/wait-for-fullscreen",
            "/org/hyperde/shell/screensaver/gamepad-activity",
        ]
        .iter()
        .map(|key| {
            let control = row_control(&context, &page, key);
            mount(&window, &control, Some(500.0));
            control
        })
        .collect();
        assert!(manual.item().effective_enabled());
        for control in &rows {
            assert!(!control.item().effective_enabled());
        }
        tap(&window, manual.item());
        window.frame(now());
        for control in &rows {
            assert!(control.item().effective_enabled());
        }
        set(&context, MANUAL, Variant::Boolean(false));
        assert!(!rows[1].item().effective_enabled());
    }

    #[test]
    fn the_start_times_are_the_idle_schemas_screen_saver_keys() {
        for (key, shown) in [
            ("/org/hyperde/shell/idle/screensaver-ac", "300 s"),
            ("/org/hyperde/shell/idle/screensaver-battery", "180 s"),
        ] {
            let (window, context) = testing::context(700.0, 600.0);
            let control = row_control(&context, &page(), key);
            mount(&window, &control, None);
            assert_eq!(control.value_text().get(), shown);
            tap(&window, &part(&control, "increment"));
            let Variant::Uint32(seconds) = get(&context, key) else {
                panic!("{key}");
            };
            assert!(seconds == 330 || seconds == 210, "{key}: {seconds}");
        }
    }

    #[test]
    fn the_hdr_rows_label_the_modes_and_curves_and_stay_enabled() {
        let (window, context) = testing::context(700.0, 700.0);
        let page = page();
        let mode = row_control(&context, &page, "/org/hyperde/shell/screensaver/hdr-mode");
        mount(&window, &mode, None);
        assert_eq!(mode.value_text().get(), "HDR passthrough");
        assert!(mode.item().effective_enabled());
        tap(&window, mode.item());
        let labels: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(labels, ["HDR passthrough", "Tone-map to SDR"]);
        assert!(context.overlay.activate("Tone-map to SDR"));
        assert_eq!(mode.value_text().get(), "Tone-map to SDR");
        let curve = row_control(
            &context,
            &page,
            "/org/hyperde/shell/screensaver/tone-mapping",
        );
        mount(&window, &curve, None);
        tap(&window, curve.item());
        let labels: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            labels,
            [
                "Automatic",
                "Spline",
                "BT.2390",
                "BT.2446a",
                "ST 2094-40",
                "ST 2094-10",
                "Hable",
                "Möbius",
                "Reinhard",
                "Clip"
            ]
        );
    }
}
