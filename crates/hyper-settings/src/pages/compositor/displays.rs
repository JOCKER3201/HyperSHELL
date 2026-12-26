// hyper-shell, no QML counterpart: the page "Displays" (monitor rules, variable refresh rate, waking monitors; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/displays";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Displays",
        summary: "Monitor rules, refresh rate, waking",
        icon: "monitor",
        keywords: &[
            "monitor",
            "screen",
            "resolution",
            "scale",
            "refresh",
            "vrr",
            "freesync",
            "gsync",
            "output",
        ],
        sections: vec![
            SectionSpec::new(
                "Monitors",
                vec![
                    RowSpec::new(key!("lists/monitors"), "Monitor rules")
                        .summary("Mode, position, scale and transform of each output")
                        .keywords(&["resolution", "position", "scale", "rotate", "hdr", "mirror"]),
                ],
            )
            .footer(
                "Outputs without a rule use their preferred mode and are placed automatically.",
            ),
            SectionSpec::new(
                "Refresh rate",
                vec![
                    RowSpec::new(key!("misc/vrr"), "Variable refresh rate")
                        .summary("Adaptive sync for monitors that support it")
                        .labels(&[
                            ("off", "Off"),
                            ("on", "Always"),
                            ("fullscreen", "Fullscreen only"),
                            ("fullscreen_game", "Fullscreen games only"),
                        ])
                        .keywords(&["adaptive sync", "freesync", "g-sync", "vrr"]),
                ],
            ),
            SectionSpec::new(
                "Power saving",
                vec![
                    RowSpec::new(
                        key!("misc/mouse-move-enables-dpms"),
                        "Wake on mouse movement",
                    )
                    .summary("Turn the monitors back on when the pointer moves"),
                    RowSpec::new(key!("misc/key-press-enables-dpms"), "Wake on key press")
                        .summary("Turn the monitors back on when a key is pressed"),
                ],
            ),
            SectionSpec::new(
                "Notices",
                vec![
                    RowSpec::new(
                        key!("misc/disable-scale-notification"),
                        "Hide scale warnings",
                    )
                    .summary("No notification when a monitor cannot use the scale it was given"),
                ],
            ),
        ],
    }
}
