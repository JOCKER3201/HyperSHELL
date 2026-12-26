// hyper-shell, no QML counterpart: the page "Animations" (switching animations on, their curves and per-animation settings; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::on;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/animations";

/// The page.
pub fn page() -> PageSpec {
    let animated = || on(key!("animations/enabled"));
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Animations",
        summary: "Window and workspace animations, curves",
        icon: "animation",
        keywords: &[
            "motion",
            "bezier",
            "spring",
            "speed",
            "transition",
            "easing",
        ],
        sections: vec![
            SectionSpec::new(
                "Animations",
                vec![
                    RowSpec::new(key!("animations/enabled"), "Animations")
                        .summary("Animate windows, workspaces and layers"),
                    RowSpec::new(
                        key!("animations/workspace-wraparound"),
                        "Wrap workspace slides",
                    )
                    .summary(
                        "Slide between the first and last workspace as if they were neighbours",
                    )
                    .enabled_when(animated()),
                    RowSpec::new(
                        key!("misc/animate-manual-resizes"),
                        "Animate manual resizing",
                    )
                    .summary("Animate windows that are moved or resized by hand")
                    .enabled_when(animated()),
                    RowSpec::new(
                        key!("misc/animate-mouse-windowdragging"),
                        "Animate dragged windows",
                    )
                    .summary("Animate windows while the mouse drags them")
                    .enabled_when(animated()),
                ],
            ),
            SectionSpec::new(
                "Curves",
                vec![
                    RowSpec::new(key!("lists/curves"), "Animation curves")
                        .summary("Bezier curves and springs the animations below can use")
                        .enabled_when(animated()),
                ],
            ),
            SectionSpec::new(
                "Animation settings",
                vec![
                    RowSpec::new(key!("lists/animations"), "Animations")
                        .summary("Speed, curve and style of each animation, by its name")
                        .enabled_when(animated()),
                ],
            ),
        ],
    }
}
