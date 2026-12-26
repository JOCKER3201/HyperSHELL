// hyper-shell, no QML counterpart: the page "Quick settings" (the shade's tiles, the disk the disk tile shows and the sound of screen recordings; docs/SETTINGS.md section 4.6).
//
// Owner: settings-pages-shell.

use crate::controls::ControlKind;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "shell/shade";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Shell,
        title: "Quick settings",
        summary: "Tiles, disk usage, screen recording",
        icon: "toggle_on",
        keywords: &["shade", "tiles", "toggles", "notification panel"],
        sections: vec![
            SectionSpec::new(
                "Tiles",
                vec![
                    RowSpec::new("/org/hyperde/shell/quick-settings", "Tile layout")
                        .summary("Puts the tiles back in their default order and sizes.")
                        .control(ControlKind::reset_action(
                            "Reset tiles",
                            Some("The quick settings tiles go back to their default layout."),
                        )),
                ],
            ),
            SectionSpec::new(
                "Disk usage",
                vec![
                    RowSpec::new("/org/hyperde/shell/disk-usage-mount", "Disk to show")
                        .summary("The mount point whose usage the disk tile shows.")
                        .control(ControlKind::Text {
                            placeholder: "/".to_owned(),
                        })
                        .keywords(&["storage", "mount"]),
                ],
            ),
            SectionSpec::new(
                "Screen recording",
                vec![
                    RowSpec::new("/org/hyperde/shell/screen-record-audio", "Sound")
                        .summary("What screen recordings take their sound from.")
                        .labels(&[
                            ("none", "No sound"),
                            ("device", "Device audio"),
                            ("microphone", "Microphone"),
                        ])
                        .keywords(&["audio", "capture"]),
                ],
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use hypertk::dconf::Variant;

    use super::*;
    use crate::overlay::OverlayKind;
    use crate::pages::shell::widgets::testing::{get, mount, printed, row_control, set, tap};
    use crate::testing;

    #[test]
    fn the_recording_sound_choice_lists_the_designed_labels_and_writes_the_nick() {
        let key = "/org/hyperde/shell/screen-record-audio";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        assert_eq!(control.value_text().get(), "No sound");
        tap(&window, control.item());
        assert_eq!(context.overlay.kind(), OverlayKind::Menu);
        let labels: Vec<String> = context
            .overlay
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        assert_eq!(labels, ["No sound", "Device audio", "Microphone"]);
        assert!(context.overlay.activate("Microphone"));
        assert_eq!(printed(&context, key), "'microphone'");
        assert_eq!(control.value_text().get(), "Microphone");
        set(&context, key, Variant::String("device".to_owned()));
        assert_eq!(control.value_text().get(), "Device audio");
    }

    #[test]
    fn the_disk_mount_text_follows_the_key() {
        let key = "/org/hyperde/shell/disk-usage-mount";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, Some(600.0));
        assert_eq!(control.value_text().get(), "/");
        set(&context, key, Variant::String("/srv".to_owned()));
        assert_eq!(control.value_text().get(), "/srv");
    }

    #[test]
    fn resetting_the_tiles_asks_first_and_restores_the_default_layout() {
        let key = "/org/hyperde/shell/quick-settings";
        let (window, context) = testing::context(700.0, 600.0);
        let control = row_control(&context, &page(), key);
        mount(&window, &control, None);
        set(
            &context,
            key,
            Variant::String("{\"version\": 1, \"tiles\": []}".to_owned()),
        );
        tap(&window, control.item());
        assert_eq!(context.overlay.kind(), OverlayKind::Dialog);
        assert!(context.overlay.activate("Reset tiles"));
        assert_eq!(get(&context, key), Variant::String("{}".to_owned()));
    }
}
