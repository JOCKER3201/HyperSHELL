// hyper-shell, no QML counterpart: the page "Gestures" (workspace swipes, closing, the scrolling layout's gestures, custom gestures; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use crate::controls::Unit;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/gestures";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Gestures",
        summary: "Workspace swipes, touch gestures",
        icon: "swipe",
        keywords: &["swipe", "touchpad", "touchscreen", "fingers", "pinch", "workspace"],
        sections: vec![
            SectionSpec::new(
                "Workspace swipe",
                vec![
                    RowSpec::new(key!("gestures/workspace-swipe-distance"), "Swipe distance")
                        .summary("How far the fingers travel to switch one workspace")
                        .unit(Unit::Px),
                    RowSpec::new(key!("gestures/workspace-swipe-touch"), "Swipe from the screen edge")
                        .summary("Switch workspaces by swiping in from the edge of a touch screen"),
                    RowSpec::new(key!("gestures/workspace-swipe-invert"), "Invert on touchpads")
                        .summary("Reverse the swipe direction on touchpads"),
                    RowSpec::new(key!("gestures/workspace-swipe-touch-invert"), "Invert on touch screens")
                        .summary("Reverse the swipe direction on touch screens"),
                    RowSpec::new(key!("gestures/workspace-swipe-cancel-ratio"), "Distance needed to switch")
                        .summary("How far a swipe must go, as a share of the distance, to complete")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("gestures/workspace-swipe-force-speed"), "Speed that always switches")
                        .summary("A swipe at least this fast, in pixels per input step, completes whatever its length")
                        .unit(Unit::Px),
                    RowSpec::new(key!("gestures/workspace-swipe-create-new"), "Create a workspace at the end")
                        .summary("Swiping past the last workspace opens a new one"),
                    RowSpec::new(key!("gestures/workspace-swipe-direction-lock"), "Lock the direction")
                        .summary("Once a swipe passes the lock distance it keeps its direction"),
                    RowSpec::new(key!("gestures/workspace-swipe-lock-threshold"), "Lock distance")
                        .summary("How far to swipe before the direction locks")
                        .unit(Unit::Px)
                        .enabled_when(super::on(key!("gestures/workspace-swipe-direction-lock"))),
                    RowSpec::new(key!("gestures/workspace-swipe-forever"), "Swipe across several workspaces")
                        .summary("A long swipe passes the neighbouring workspaces instead of stopping at them"),
                    RowSpec::new(key!("gestures/workspace-swipe-use-r"), "Skip empty workspaces")
                        .summary("Find workspaces among the used ones only, not by number"),
                ],
            ),
            SectionSpec::new(
                "Closing windows",
                vec![
                    RowSpec::new(key!("gestures/close-max-timeout"), "Close gesture time limit")
                        .summary("How long the close gesture may take")
                        .unit(Unit::Ms),
                ],
            ),
            SectionSpec::new(
                "Scrolling layout",
                vec![
                    RowSpec::new(key!("gestures/scrolling/move-snap-to-grid"), "Snap to the grid")
                        .summary("Releasing the move gesture settles the columns on the grid"),
                    RowSpec::new(key!("gestures/scrolling/move-snap-cursor"), "Move the pointer to the focused window")
                        .summary("Releasing the move gesture puts the pointer on the window that got focus"),
                ],
            ),
            SectionSpec::new(
                "Custom gestures",
                vec![
                    RowSpec::new(key!("lists/gestures"), "Gestures")
                        .summary("Finger count, direction and the action each gesture runs"),
                ],
            ),
        ],
    }
}
