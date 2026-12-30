// hyper-shell, no QML counterpart: the page "Screen recording and storage" (docs/SETTINGS.md section 5.2): what screen
// recordings take their sound from, and which disk the quick settings' storage tile shows.
//
// Owner: settings-desktop.

use super::CATEGORY;
use crate::controls::ControlKind;
use crate::page::{PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub(super) const ID: &str = "desktop/recording";

/// The page.
pub(super) fn page() -> PageSpec {
    PageSpec::new(
        ID,
        CATEGORY,
        "Screen recording and storage",
        "screen_record",
    )
    .hint("Recording sound, the disk the storage tile shows")
    .keywords(&["capture", "audio", "microphone", "disk", "storage", "mount"])
    .section(SectionSpec::new(
        "Screen recording",
        vec![
            RowSpec::key(shell_key!("screen-record-audio"), "Sound")
                .summary("What screen recordings take their sound from.")
                .control(ControlKind::button_group(&[
                    ("none", "No sound"),
                    ("device", "Device audio"),
                    ("microphone", "Microphone"),
                ]))
                .keywords(&["audio", "capture", "microphone"]),
        ],
    ))
    .section(SectionSpec::new(
        "Storage",
        vec![
            RowSpec::key(
                shell_key!("disk-usage-mount"),
                "Disk shown in quick settings",
            )
            .summary("The mount point whose usage the storage tile shows.")
            .control(ControlKind::Text {
                placeholder: "/".to_owned(),
            })
            .keywords(&["storage", "mount", "disk usage"]),
        ],
    ))
}
