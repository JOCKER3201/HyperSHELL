// hyper-shell, no QML counterpart: the page "On-screen keyboards" (where the desktop keyboard goes on each display; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use super::widgets;
use crate::controls::ControlKind;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/keyboards";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "On-screen keyboards",
        summary: "Docked or floating, per display",
        icon: "keyboard",
        keywords: &["virtual keyboard", "touch", "typing"],
        sections: vec![SectionSpec::new(
            "Desktop keyboard",
            vec![
                RowSpec::custom(
                    "shell/keyboards/modes",
                    "Keyboard mode",
                    &["/org/hyperde/shell/keyboard-modes"],
                    widgets::keyboard_modes::build,
                )
                .summary(
                    "A docked keyboard takes part of the bottom edge of the screen and windows resize above it; a floating one lies over the windows.",
                )
                .keywords(&["docked", "floating", "dock"]),
                RowSpec::new("/org/hyperde/shell/keyboard-positions", "Floating keyboard positions")
                    .summary("Where the floating keyboard stands on each display.")
                    .control(ControlKind::reset_action("Reset floating positions", None)),
            ],
        )
        .footer("Only screens of 10 inches and more can show a floating keyboard.")],
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use hypertk::dconf::Variant;

    use super::*;
    use crate::controls::Control;
    use crate::overlay::OverlayKind;
    use crate::pages::shell::widgets::keyboard_modes::{
        self, KeyboardModesControl, modes_of, segment_of, with_segment,
    };
    use crate::pages::shell::widgets::set_test_outputs;
    use crate::pages::shell::widgets::testing::{get, mount, printed, row_control, set, tap};
    use crate::testing;

    const MODES: &str = "/org/hyperde/shell/keyboard-modes";

    fn modes(
        outputs: &[&str],
    ) -> (
        hypertk::testing::HeadlessWindow,
        Rc<crate::page::PageContext>,
        Rc<KeyboardModesControl>,
    ) {
        set_test_outputs(outputs);
        let (window, context) = testing::context(700.0, 600.0);
        let row = page()
            .row("shell/keyboards/modes")
            .cloned()
            .expect("the row");
        let control = keyboard_modes::build_typed(&context, &row).expect("the key is in the model");
        let dynamic: Rc<dyn Control> = control.clone();
        mount(&window, &dynamic, Some(600.0));
        (window, context, control)
    }

    #[test]
    fn a_floating_segment_writes_floating_and_a_docked_one_removes_the_entry() {
        let (window, context, control) = modes(&["DP-1"]);
        assert_eq!(control.row_count(), 1);
        assert_eq!(control.value_text().get(), "Docked");
        let segments = control.segments_of("DP-1").expect("a row for DP-1");
        assert_eq!(segments.len(), 2);
        tap(&window, &segments[1]);
        assert_eq!(printed(&context, MODES), "{'DP-1': 'floating'}");
        assert_eq!(control.value_text().get(), "Floating on DP-1");
        tap(&window, &segments[0]);
        assert_eq!(printed(&context, MODES), "{}");
        assert_eq!(control.value_text().get(), "Docked");
    }

    #[test]
    fn the_segments_follow_the_value_and_unknown_modes_read_as_docked() {
        let (_window, context, control) = modes(&["DP-1", "HDMI-A-1"]);
        let value = Variant::parse(
            "{'HDMI-A-1': 'floating', 'DP-2': 'docked', 'DP-1': 'something-else'}",
            Some(&hypertk::dconf::VariantType::new("a{ss}").unwrap()),
        )
        .unwrap();
        set(&context, MODES, value.clone());
        // The outputs of the value are listed with the connected ones.
        assert_eq!(control.row_count(), 3);
        let modes = modes_of(&get(&context, MODES));
        assert_eq!(segment_of(&modes, "HDMI-A-1"), 1);
        assert_eq!(segment_of(&modes, "DP-2"), 0);
        assert_eq!(segment_of(&modes, "DP-1"), 0);
        assert_eq!(segment_of(&modes, "NOT-THERE"), 0);
        assert_eq!(control.value_text().get(), "Floating on HDMI-A-1");
    }

    #[test]
    fn modes_are_written_as_the_shell_reads_them() {
        let start: BTreeMap<String, String> =
            BTreeMap::from([("DP-1".to_owned(), "floating".to_owned())]);
        let both = with_segment(start.clone(), "DP-2", 1);
        assert_eq!(both.len(), 2);
        assert_eq!(both["DP-2"], "floating");
        assert_eq!(
            with_segment(both, "DP-1", 0),
            BTreeMap::from([("DP-2".to_owned(), "floating".to_owned())])
        );
        assert!(modes_of(&Variant::Boolean(true)).is_empty());
    }

    #[test]
    fn resetting_the_floating_positions_needs_no_confirmation() {
        let key = "/org/hyperde/shell/keyboard-positions";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        set(
            &context,
            key,
            Variant::parse(
                "{'DP-1': (10.0, 20.0)}",
                Some(&hypertk::dconf::VariantType::new("a{s(dd)}").unwrap()),
            )
            .unwrap(),
        );
        tap(&window, control.item());
        assert_eq!(context.overlay.kind(), OverlayKind::None);
        assert_eq!(printed(&context, key), "{}");
    }
}
