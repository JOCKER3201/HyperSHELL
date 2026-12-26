// hyper-shell, no QML counterpart: the page "Workspaces" (switching, special workspaces, new windows' workspaces, workspace rules; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::Unit;
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "compositor/workspaces";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Workspaces",
        summary: "Switching, special workspaces, rules",
        icon: "view_carousel",
        keywords: &["desktop", "virtual desktop", "special", "scratchpad", "rule"],
        sections: vec![
            SectionSpec::new(
                "Switching",
                vec![
                    RowSpec::new(key!("binds/workspace-back-and-forth"), "Switch back to the previous workspace")
                        .summary("Going to the workspace you are on returns to the previous one")
                        .labels(&[
                            ("disabled", "Off"),
                            ("all_monitors", "Across all monitors"),
                            ("per_monitor", "On each monitor"),
                        ]),
                    RowSpec::new(key!("binds/allow-workspace-cycles"), "Remember previous workspaces")
                        .summary("Workspaces keep their previous workspace instead of forgetting it"),
                    RowSpec::new(key!("binds/workspace-center-on"), "Centre the pointer on")
                        .summary("Where the pointer goes after switching workspaces")
                        .control(widgets::int_choice(&[(0, "The workspace"), (1, "The last active window")])),
                    RowSpec::new(key!("binds/hide-special-on-workspace-change"), "Hide the special workspace")
                        .summary("Changing workspace closes the special workspace on that monitor"),
                ],
            ),
            SectionSpec::new(
                "Special workspace",
                vec![
                    RowSpec::new(key!("misc/close-special-on-empty"), "Close when empty")
                        .summary("Close a special workspace when its last window is gone"),
                ],
            ),
            SectionSpec::new(
                "New windows",
                vec![
                    RowSpec::new(key!("misc/initial-workspace-tracking"), "Open on the launching workspace")
                        .summary("A window opens on the workspace its program was started from")
                        .control(widgets::int_choice(&[
                            (0, "Off"),
                            (1, "For the first window"),
                            (2, "For every window it opens"),
                        ])),
                    RowSpec::new(key!("misc/initial-workspace-token-timeout"), "Launch tracking time")
                        .summary("How long a window has to open before its program's launch workspace is forgotten")
                        .unit(Unit::Seconds)
                        .enabled_when(Condition::NotEquals(
                            KeyRef::new(key!("misc/initial-workspace-tracking")),
                            "0",
                        )),
                ],
            ),
            SectionSpec::new(
                "Rules",
                vec![
                    RowSpec::new(key!("lists/workspace-rules"), "Workspace rules")
                        .summary("Names, monitors, gaps and defaults of individual workspaces"),
                ],
            ),
        ],
    }
}
