// hyper-shell, no QML counterpart: the page "Gaps and borders" (gaps, borders, their colours, resizing by the border, snapping; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::on;
use crate::controls::Unit;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/gaps";

/// The page.
pub fn page() -> PageSpec {
    let resizing = || on(key!("general/resize-on-border"));
    let snapping = || on(key!("general/snap/enabled"));
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Gaps and borders",
        summary: "Gaps, borders, snapping",
        icon: "border_style",
        keywords: &["spacing", "margin", "outline", "snap", "resize"],
        sections: vec![
            SectionSpec::new(
                "Gaps",
                vec![
                    RowSpec::new(key!("general/gaps-in"), "Between windows")
                        .summary("Space between neighbouring windows: top, right, bottom, left")
                        .unit(Unit::Px),
                    RowSpec::new(key!("general/gaps-out"), "Around windows")
                        .summary("Space between windows and the monitor edges")
                        .unit(Unit::Px),
                    RowSpec::new(key!("general/float-gaps"), "Around floating windows")
                        .summary("Space kept at the monitor edges for floating windows; 0 uses the setting above")
                        .unit(Unit::Px),
                    RowSpec::new(key!("general/gaps-workspaces"), "Between workspaces")
                        .summary("Space between workspaces while they slide; adds to the gap around windows")
                        .unit(Unit::Px),
                ],
            ),
            SectionSpec::new(
                "Borders",
                vec![
                    RowSpec::new(key!("general/border-size"), "Border size")
                        .summary("The width of the line around windows")
                        .unit(Unit::Px),
                    RowSpec::new(key!("general/col-active-border"), "Active window")
                        .summary("The border of the focused window"),
                    RowSpec::new(key!("general/col-inactive-border"), "Inactive windows")
                        .summary("The border of windows that are not focused"),
                    RowSpec::new(key!("general/col-nogroup-border-active"), "Active, cannot join a group")
                        .summary("The border of the focused window when it cannot be grouped"),
                    RowSpec::new(key!("general/col-nogroup-border"), "Inactive, cannot join a group")
                        .summary("The border of other windows that cannot be grouped"),
                    RowSpec::new(key!("decoration/border-part-of-window"), "Border counts as window")
                        .summary("Clicks on the border reach the window, and the border is inside its size"),
                ],
            ),
            SectionSpec::new(
                "Resizing",
                vec![
                    RowSpec::new(key!("general/resize-on-border"), "Resize by dragging borders")
                        .summary("Drag the border or the gap between windows to resize"),
                    RowSpec::new(key!("general/extend-border-grab-area"), "Grab area")
                        .summary("How far around the border a drag still grabs it")
                        .unit(Unit::Px)
                        .enabled_when(resizing()),
                    RowSpec::new(key!("general/hover-icon-on-border"), "Resize pointer on hover")
                        .summary("Show a resize pointer over borders")
                        .enabled_when(resizing()),
                    RowSpec::new(key!("general/resize-corner"), "Resize corner")
                        .summary("Always resize floating windows from this corner")
                        .labels(&[
                            ("disable", "Off, use the nearest"),
                            ("top_left", "Top left"),
                            ("top_right", "Top right"),
                            ("bottom_right", "Bottom right"),
                            ("bottom_left", "Bottom left"),
                        ]),
                ],
            ),
            SectionSpec::new(
                "Snapping",
                vec![
                    RowSpec::new(key!("general/snap/enabled"), "Snap floating windows")
                        .summary("Floating windows snap to each other and to the monitor edges"),
                    RowSpec::new(key!("general/snap/window-gap"), "Distance to windows")
                        .summary("How close a window gets to another before it snaps")
                        .unit(Unit::Px)
                        .enabled_when(snapping()),
                    RowSpec::new(key!("general/snap/monitor-gap"), "Distance to monitor edges")
                        .summary("How close a window gets to a monitor edge before it snaps")
                        .unit(Unit::Px)
                        .enabled_when(snapping()),
                    RowSpec::new(key!("general/snap/border-overlap"), "Overlap borders")
                        .summary("Snapped windows leave one border's width between them")
                        .enabled_when(snapping()),
                    RowSpec::new(key!("general/snap/respect-gaps"), "Keep gaps")
                        .summary("Snapped windows keep the gaps between windows")
                        .enabled_when(snapping()),
                ],
            ),
        ],
    }
}
