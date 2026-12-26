// hyper-shell, no QML counterpart: the page "Cursor" (hiding, rendering, warping and zooming the pointer; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/cursor";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Cursor",
        summary: "Hiding, rendering, warping, zoom",
        icon: "arrow_selector_tool",
        keywords: &["pointer", "mouse", "hardware cursor", "theme", "warp", "zoom", "magnifier"],
        sections: vec![
            SectionSpec::new(
                "Visibility",
                vec![
                    RowSpec::new(key!("cursor/invisible"), "Hide the cursor")
                        .summary("Do not draw the cursor at all"),
                    RowSpec::new(key!("cursor/inactive-timeout"), "Hide when idle")
                        .summary("Hide the cursor after this long without movement; 0 never hides it")
                        .control(ControlKind::spin_box(0.0, 1000.0, 0.5, Unit::Seconds)),
                    RowSpec::new(key!("cursor/hide-on-key-press"), "Hide while typing")
                        .summary("Hide the cursor on a key press until the mouse moves"),
                    RowSpec::new(key!("cursor/hide-on-touch"), "Hide after touch")
                        .summary("Hide the cursor after touch input until the mouse is used"),
                    RowSpec::new(key!("cursor/hide-on-tablet"), "Hide after pen input")
                        .summary("Hide the cursor after tablet input until the mouse is used"),
                ],
            ),
            SectionSpec::new(
                "Rendering",
                vec![
                    RowSpec::new(key!("cursor/no-hardware-cursors"), "Disable hardware cursors")
                        .summary("Draw the cursor in software; use it if the cursor flickers or disappears")
                        .labels(&[("Disabled", "Disabled"), ("Enabled", "Enabled"), ("Auto", "Auto")]),
                    RowSpec::new(key!("cursor/use-cpu-buffer"), "Draw hardware cursors on the CPU")
                        .summary("A workaround for graphics drivers that mishandle cursor buffers")
                        .labels(&[("disable", "Disabled"), ("enable", "Enabled"), ("auto", "Auto")]),
                    RowSpec::new(key!("cursor/no-break-fs-vrr"), "Pointer and adaptive sync")
                        .summary("Pointer movement schedules no extra frames for fullscreen apps with adaptive sync")
                        .labels(&[("disable", "Disabled"), ("enable", "Enabled"), ("auto", "Auto")]),
                    RowSpec::new(key!("cursor/min-refresh-rate"), "Lowest refresh rate")
                        .summary("The lowest rate pointer movement may push the screen to while the setting above is active")
                        .unit(Unit::Hertz),
                    RowSpec::new(key!("cursor/hotspot-padding"), "Keep inside the screen")
                        .summary("Space between the cursor's tip and the screen edges")
                        .unit(Unit::Px),
                    RowSpec::new(key!("cursor/enable-hyprcursor"), "Hyprcursor themes")
                        .summary("Support the Hyprcursor theme format"),
                    RowSpec::new(key!("cursor/sync-gsettings-theme"), "Follow the desktop cursor theme")
                        .summary("Use the cursor theme from the desktop settings"),
                ],
            ),
            SectionSpec::new(
                "Warping",
                vec![
                    RowSpec::new(key!("cursor/no-warps"), "Never warp the cursor")
                        .summary("The compositor does not move the cursor by itself"),
                    RowSpec::new(key!("cursor/persistent-warps"), "Remember position in windows")
                        .summary("Refocusing a window puts the cursor back where it was in that window"),
                    RowSpec::new(key!("cursor/warp-on-change-workspace"), "After changing workspace")
                        .summary("Move the cursor to the last focused window")
                        .labels(&[("disable", "Never"), ("enable", "Yes"), ("force", "Always, even if it is inside")]),
                    RowSpec::new(key!("cursor/warp-on-monitor-change"), "After changing monitor")
                        .summary("Move the cursor to the last focused window")
                        .labels(&[
                            ("same_as_warp_on_change_workspace", "Same as for workspaces"),
                            ("disable", "Never"),
                            ("enable", "Yes"),
                            ("force", "Always, even if it is inside"),
                        ]),
                    RowSpec::new(key!("cursor/warp-on-toggle-special"), "After opening a special workspace")
                        .summary("Move the cursor to the last focused window")
                        .labels(&[("disable", "Never"), ("enable", "Yes"), ("force", "Always, even if it is inside")]),
                    RowSpec::new(key!("cursor/warp-back-after-non-mouse-input"), "Return after keyboard or pen")
                        .summary("Put the cursor back where it was after another device moved it"),
                    widgets::text_row(key!("cursor/default-monitor"), "Starting monitor", widgets::text_default)
                        .summary("The monitor the cursor starts on, by its name"),
                ],
            ),
            SectionSpec::new(
                "Zoom",
                vec![
                    RowSpec::new(key!("cursor/zoom-factor"), "Zoom level")
                        .summary("How far the screen zooms around the cursor; 1 is no zoom")
                        .unit(Unit::Factor),
                    RowSpec::new(key!("cursor/zoom-rigid"), "Follow the cursor rigidly")
                        .summary("The zoomed view moves with the cursor instead of trailing it"),
                    RowSpec::new(key!("cursor/zoom-disable-aa"), "Pixelated zoom")
                        .summary("No smoothing while zoomed in"),
                    RowSpec::new(key!("cursor/zoom-detached-camera"), "Detach the view from the cursor")
                        .summary("The zoomed view stays put until the cursor reaches its edge"),
                ],
            ),
        ],
    }
}
