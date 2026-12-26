// hyper-shell, no QML counterpart: the page "Startup and permissions" (environment, startup commands, permissions, notices; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::on;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/startup";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Startup and permissions",
        summary: "Environment, startup commands, permissions",
        icon: "rocket_launch",
        keywords: &["autostart", "exec", "environment", "variable", "screen sharing", "plugin", "update"],
        sections: vec![
            SectionSpec::new(
                "Environment",
                vec![
                    RowSpec::new(key!("lists/env"), "Environment variables")
                        .summary("Variables set for the compositor and every program it starts"),
                ],
            ),
            SectionSpec::new(
                "Startup commands",
                vec![
                    RowSpec::new(key!("lists/exec"), "Commands")
                        .summary("Programs run at startup, on reload or on exit")
                        .keywords(&["autostart", "run"]),
                ],
            ),
            SectionSpec::new(
                "Permissions",
                vec![
                    RowSpec::new(key!("ecosystem/enforce-permissions"), "Enforce permissions")
                        .summary("Ask before programs capture the screen, read the pointer or use plugins"),
                    RowSpec::new(key!("lists/permissions"), "Permission rules")
                        .summary("Which programs may do what, matched by their file")
                        .enabled_when(on(key!("ecosystem/enforce-permissions"))),
                ],
            ),
            SectionSpec::new(
                "Notices",
                vec![
                    RowSpec::new(key!("ecosystem/no-update-news"), "Hide update news")
                        .summary("No pop-up with news after an update"),
                    RowSpec::new(key!("ecosystem/no-donation-nag"), "Hide donation reminders")
                        .summary("No pop-up asking for donations"),
                ],
            ),
        ],
    }
}
