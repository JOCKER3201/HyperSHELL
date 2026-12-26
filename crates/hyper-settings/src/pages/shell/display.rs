// hyper-shell, no QML counterpart: the page "Display" (the shell's size on screen, Night Light and the screen effects; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use super::widgets;
use crate::controls::{ControlKind, Unit};
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "shell/display";

/// The key that turns Night Light's schedule to times of the day.
const SCHEDULE: KeyRef = KeyRef::new("/org/hyperde/shell/night-light-schedule");
/// The key that turns Extra dim on.
const EXTRA_DIM: KeyRef = KeyRef::new("/org/hyperde/shell/extra-dim");

/// The page.
pub fn page() -> PageSpec {
    let custom_schedule = Condition::Equals(SCHEDULE, "custom");
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Display",
        summary: "Size, night light, screen effects",
        icon: "display_settings",
        keywords: &["screen", "monitor", "scale", "zoom", "dpi", "blue light", "dim", "colour blind"],
        sections: vec![
            SectionSpec::new(
                "Size",
                vec![
                    RowSpec::new("/org/hyperde/shell/display-size", "Display size")
                        .summary("Makes everything the shell draws larger or smaller.")
                        .control(ControlKind::slider(0.5, 2.0, 0.05, Unit::Factor))
                        .keywords(&["scale", "zoom", "dpi"]),
                    RowSpec::new("/org/hyperde/shell/frame-scale", "Frame thickness")
                        .summary("The width of the frame around the screen, against its default.")
                        .control(ControlKind::slider(0.5, 2.0, 0.05, Unit::Factor)),
                    RowSpec::custom(
                        "shell/display/screens",
                        "Screen sizes",
                        &["/org/hyperde/shell/displays"],
                        widgets::displays::build,
                    )
                    .summary(
                        "The diagonal of each display in inches, for a screen that reports no size or a wrong one. 0 removes it.",
                    )
                    .keywords(&["diagonal", "inches", "monitor"]),
                ],
            ),
            SectionSpec::new(
                "Night light",
                vec![
                    RowSpec::new("/org/hyperde/shell/night-light", "Night light")
                        .summary("Warms the screen's colours.")
                        .keywords(&["blue light", "warm", "evening"]),
                    RowSpec::new("/org/hyperde/shell/night-light-temperature", "Colour temperature")
                        .summary("Lower is warmer.")
                        .control(ControlKind::spin_box(1000.0, 6000.0, 100.0, Unit::Kelvin)),
                    RowSpec::new("/org/hyperde/shell/night-light-schedule", "Schedule")
                        .summary("Turn it on yourself, or between two times of the day.")
                        .labels(&[("manual", "Manual"), ("custom", "Custom schedule")]),
                    RowSpec::new("/org/hyperde/shell/night-light-start", "Turn on at")
                        .summary("A time of day as HH:MM.")
                        .control(ControlKind::Text {
                            placeholder: "HH:MM".to_owned(),
                        })
                        .visible_when(custom_schedule.clone()),
                    RowSpec::new("/org/hyperde/shell/night-light-end", "Turn off at")
                        .summary("A time of day as HH:MM.")
                        .control(ControlKind::Text {
                            placeholder: "HH:MM".to_owned(),
                        })
                        .visible_when(custom_schedule),
                ],
            ),
            SectionSpec::new(
                "Screen effects",
                vec![
                    RowSpec::new("/org/hyperde/shell/invert-colors", "Colour inversion")
                        .summary("Swaps light and dark colours on the whole screen.")
                        .keywords(&["invert", "negative"]),
                    RowSpec::new("/org/hyperde/shell/color-correction", "Colour correction")
                        .summary("Shifts colours for people who see some of them less well.")
                        .labels(&[
                            ("none", "None"),
                            ("deuteranomaly", "Deuteranomaly (red-green)"),
                            ("protanomaly", "Protanomaly (red-green)"),
                            ("tritanomaly", "Tritanomaly (blue-yellow)"),
                            ("grayscale", "Grayscale"),
                        ])
                        .keywords(&["colour blind", "color blind", "daltonizer"]),
                    RowSpec::new("/org/hyperde/shell/extra-dim", "Extra dim")
                        .summary("Makes the screen dimmer than its lowest brightness."),
                    RowSpec::new("/org/hyperde/shell/extra-dim-intensity", "Extra dim intensity")
                        .summary("How much Extra dim darkens the screen.")
                        .unit(Unit::Fraction)
                        .enabled_when(Condition::True(EXTRA_DIM)),
                ],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use hypertk::dconf::Variant;
    use hypertk::gvariant::FromVariant;
    use std::collections::BTreeMap;

    use super::*;
    use crate::controls::Control;
    use crate::page::holds;
    use crate::pages::shell::widgets::displays::{
        self, DisplaysControl, diagonal_of, dict_of, with_diagonal,
    };
    use crate::pages::shell::widgets::set_test_outputs;
    use crate::pages::shell::widgets::testing::{
        get, mount, now, part, printed, row_control, set, tap, tap_right_end,
    };
    use crate::testing;

    fn mounted(
        id: &str,
        width: Option<f32>,
    ) -> (
        hypertk::testing::HeadlessWindow,
        Rc<crate::page::PageContext>,
        Rc<dyn Control>,
    ) {
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), id);
        mount(&window, &control, width);
        (window, context, control)
    }

    #[test]
    fn the_size_sliders_write_the_designed_ends() {
        for key in [
            "/org/hyperde/shell/display-size",
            "/org/hyperde/shell/frame-scale",
        ] {
            let (window, context, control) = mounted(key, Some(600.0));
            assert_eq!(control.value_text().get(), "1.00×", "{key}");
            tap_right_end(&window, &part(&control, "track"));
            assert_eq!(get(&context, key), Variant::Double(2.0), "{key}");
            assert_eq!(control.value_text().get(), "2.00×", "{key}");
            // A click at the left end writes the minimum.
            hypertk::settle();
            let track = part(&control, "track");
            let at = track.map_to_item(
                hypertk::core::geom::Point::new(0.0, track.height.get() / 2.0),
                None,
            );
            crate::pages::shell::widgets::testing::tap_at(&window, at);
            assert_eq!(get(&context, key), Variant::Double(0.5), "{key}");
        }
    }

    #[test]
    fn the_times_of_the_custom_schedule_show_only_for_it() {
        let (_window, context) = testing::context(700.0, 600.0);
        let page = page();
        let start = page.row("/org/hyperde/shell/night-light-start").unwrap();
        let end = page.row("/org/hyperde/shell/night-light-end").unwrap();
        let schedule = "/org/hyperde/shell/night-light-schedule";
        for row in [start, end] {
            assert!(!holds(row.visible_when.as_ref().unwrap(), &context.store));
        }
        set(&context, schedule, Variant::String("custom".to_owned()));
        for row in [start, end] {
            assert!(holds(row.visible_when.as_ref().unwrap(), &context.store));
        }
        set(&context, schedule, Variant::String("manual".to_owned()));
        assert!(!holds(start.visible_when.as_ref().unwrap(), &context.store));
    }

    #[test]
    fn the_schedule_choice_offers_manual_and_custom() {
        let (window, context, control) = mounted("/org/hyperde/shell/night-light-schedule", None);
        assert_eq!(control.value_text().get(), "Manual");
        tap(&window, control.item());
        let labels: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(labels, ["Manual", "Custom schedule"]);
        assert!(context.overlay.activate("Custom schedule"));
        assert_eq!(
            printed(&context, "/org/hyperde/shell/night-light-schedule"),
            "'custom'"
        );
    }

    #[test]
    fn the_temperature_steps_by_100_kelvin_inside_its_range() {
        let key = "/org/hyperde/shell/night-light-temperature";
        let (window, context, control) = mounted(key, None);
        assert_eq!(control.value_text().get(), "4000 K");
        tap(&window, &part(&control, "increment"));
        assert_eq!(get(&context, key), Variant::Uint32(4100));
        set(&context, key, Variant::Uint32(6000));
        tap(&window, &part(&control, "increment"));
        assert_eq!(get(&context, key), Variant::Uint32(6000));
    }

    #[test]
    fn the_extra_dim_intensity_waits_for_extra_dim() {
        let (window, context, control) =
            mounted("/org/hyperde/shell/extra-dim-intensity", Some(600.0));
        assert!(!control.item().effective_enabled());
        assert_eq!(control.value_text().get(), "50 %");
        set(
            &context,
            "/org/hyperde/shell/extra-dim",
            Variant::Boolean(true),
        );
        window.frame(now());
        assert!(control.item().effective_enabled());
        tap_right_end(&window, &part(&control, "track"));
        assert_eq!(
            get(&context, "/org/hyperde/shell/extra-dim-intensity"),
            Variant::Double(1.0)
        );
    }

    #[test]
    fn the_colour_correction_choice_has_the_designed_labels() {
        let (window, context, control) = mounted("/org/hyperde/shell/color-correction", None);
        assert_eq!(control.value_text().get(), "None");
        tap(&window, control.item());
        let labels: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            labels,
            [
                "None",
                "Deuteranomaly (red-green)",
                "Protanomaly (red-green)",
                "Tritanomaly (blue-yellow)",
                "Grayscale"
            ]
        );
        assert!(context.overlay.activate("Tritanomaly (blue-yellow)"));
        assert_eq!(control.value_text().get(), "Tritanomaly (blue-yellow)");
        assert_eq!(
            printed(&context, "/org/hyperde/shell/color-correction"),
            "'tritanomaly'"
        );
    }

    // The displays row: its rows are the outputs the compositor reports (here a stand-in) and the ones the value has.

    const DISPLAYS: &str = "/org/hyperde/shell/displays";

    fn displays(
        outputs: &[&str],
    ) -> (
        hypertk::testing::HeadlessWindow,
        Rc<crate::page::PageContext>,
        Rc<DisplaysControl>,
    ) {
        set_test_outputs(outputs);
        let (window, context) = testing::context(700.0, 600.0);
        let row = page()
            .row("shell/display/screens")
            .cloned()
            .expect("the row");
        let control = displays::build_typed(&context, &row).expect("the key is in the model");
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        (window, context, control)
    }

    #[test]
    fn the_displays_row_writes_a_diagonal_into_the_dictionary() {
        let (window, context, control) = displays(&["DP-1"]);
        assert_eq!(control.row_count(), 1);
        assert_eq!(control.value_text().get(), "None set");
        let parts = control.parts_of("DP-1").expect("a row for DP-1");
        // Typing 27 and leaving the field.
        parts.input.text.set("27".to_owned());
        parts.input.editing_finished.emit(());
        assert_eq!(
            printed(&context, DISPLAYS),
            "{'DP-1': {'diagonal': <27.0>}}"
        );
        assert_eq!(control.value_text().get(), "DP-1 27.0″");
        // The buttons step by a tenth of an inch.
        tap(&window, &parts.increment);
        assert_eq!(
            diagonal_of(&dict_of(&get(&context, DISPLAYS)), "DP-1"),
            27.1
        );
        tap(&window, &parts.decrement);
        tap(&window, &parts.decrement);
        assert_eq!(
            diagonal_of(&dict_of(&get(&context, DISPLAYS)), "DP-1"),
            26.9
        );
    }

    #[test]
    fn a_diagonal_of_zero_removes_the_output_from_the_dictionary() {
        let (_window, context, control) = displays(&["DP-1"]);
        let parts = control.parts_of("DP-1").unwrap();
        parts.input.text.set("27".to_owned());
        parts.input.editing_finished.emit(());
        parts.input.text.set("0".to_owned());
        parts.input.editing_finished.emit(());
        assert_eq!(dict_of(&get(&context, DISPLAYS)), BTreeMap::new());
        assert_eq!(printed(&context, DISPLAYS), "{}");
        // The row stays: the output is still connected.
        assert_eq!(control.row_count(), 1);
    }

    #[test]
    fn outputs_in_the_value_and_connected_ones_are_listed_together() {
        let (_window, context, control) = displays(&["HDMI-A-1", "DP-1"]);
        set(
            &context,
            DISPLAYS,
            Variant::parse(
                "{'DP-3': {'diagonal': <24.0>}, 'DP-1': {'diagonal': <27.0>}}",
                Some(&hypertk::dconf::VariantType::new("a{sa{sv}}").unwrap()),
            )
            .unwrap(),
        );
        assert_eq!(control.row_count(), 3);
        for output in ["DP-1", "DP-3", "HDMI-A-1"] {
            assert!(control.parts_of(output).is_some(), "{output}");
        }
        assert_eq!(control.value_text().get(), "DP-1 27.0″, DP-3 24.0″");
        // An external change shows in the row's field.
        let field = control.parts_of("DP-3").unwrap().input;
        assert_eq!(field.text.get(), "24.0″");
    }

    #[test]
    fn other_properties_of_an_output_survive_a_diagonal_change() {
        let dict: BTreeMap<String, BTreeMap<String, Variant>> = BTreeMap::from([(
            "DP-1".to_owned(),
            BTreeMap::from([
                ("diagonal".to_owned(), Variant::Double(27.0)),
                ("other".to_owned(), Variant::Int32(5)),
            ]),
        )]);
        let removed = with_diagonal(dict.clone(), "DP-1", 0.0);
        assert_eq!(removed["DP-1"].len(), 1);
        assert!(removed["DP-1"].contains_key("other"));
        let changed = with_diagonal(dict, "DP-1", 31.5);
        assert_eq!(diagonal_of(&changed, "DP-1"), 31.5);
        assert_eq!(changed["DP-1"]["other"], Variant::Int32(5));
        // The text a dictionary is written as: `a{sa{sv}}`.
        let written = <BTreeMap<String, BTreeMap<String, Variant>> as hypertk::gvariant::ToVariant>::to_variant(&changed);
        assert_eq!(written.variant_type().as_str(), "a{sa{sv}}");
        assert_eq!(
            BTreeMap::<String, BTreeMap<String, Variant>>::from_variant(&written),
            Some(changed)
        );
    }

    #[test]
    fn without_outputs_the_row_says_so() {
        let (_window, _context, control) = displays(&[]);
        assert_eq!(control.row_count(), 0);
        assert_eq!(control.value_text().get(), "None set");
    }
}
