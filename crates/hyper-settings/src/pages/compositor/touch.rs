// hyper-shell, no QML counterpart: the page "Touch and tablet" (touch screens, drawing tablets and their tools; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::Unit;
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "compositor/touch";

/// The labels of the input transforms the schema allows (the monitor transforms: rotations, then flipped ones).
const TRANSFORMS: &[(i64, &str)] = &[
    (0, "Normal"),
    (1, "Rotated 90°"),
    (2, "Rotated 180°"),
    (3, "Rotated 270°"),
    (4, "Flipped"),
    (5, "Flipped, rotated 90°"),
    (6, "Flipped, rotated 180°"),
];

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Touch and tablet",
        summary: "Touch screens, drawing tablets, pens",
        icon: "stylus",
        keywords: &["touchscreen", "pen", "stylus", "wacom", "digitizer", "eraser", "pressure"],
        sections: vec![
            SectionSpec::new(
                "Touch screens",
                vec![
                    RowSpec::new(key!("input/touchdevice/enabled"), "Touch input")
                        .summary("Accept input from touch screens"),
                    RowSpec::new(key!("input/touchdevice/transform"), "Orientation")
                        .summary("Turn or flip the touch input to match the screen")
                        .control(widgets::int_choice(TRANSFORMS)),
                    widgets::text_row(key!("input/touchdevice/output"), "Monitor", widgets::text_auto)
                        .summary("The monitor the touch screens belong to, by its name"),
                ],
            ),
            SectionSpec::new(
                "Tablets",
                vec![
                    RowSpec::new(key!("input/tablet/enabled"), "Tablet input")
                        .summary("Accept input from drawing tablets"),
                    RowSpec::new(key!("input/tablet/transform"), "Orientation")
                        .summary("Turn or flip the tablet input")
                        .control(widgets::int_choice(TRANSFORMS)),
                    widgets::text_row(key!("input/tablet/output"), "Monitor", widgets::text_none)
                        .summary("The monitor the tablets are mapped to, by its name"),
                    RowSpec::new(key!("input/tablet/left-handed"), "Left-handed")
                        .summary("Rotate the tablet by 180 degrees"),
                    RowSpec::new(key!("input/tablet/relative-input"), "Relative movement")
                        .summary("Move the pointer like a mouse instead of mapping the tablet to the screen"),
                    RowSpec::new(key!("input/tablet/region-position"), "Mapped region position")
                        .summary("Where the mapped part of the monitor layout starts")
                        .unit(Unit::Px),
                    RowSpec::new(key!("input/tablet/absolute-region-position"), "Region position is absolute")
                        .summary("Read the region position in the whole monitor layout, not in the monitor"),
                    RowSpec::new(key!("input/tablet/region-size"), "Mapped region size")
                        .summary("The size of the mapped part; zero maps the whole monitor")
                        .unit(Unit::Px),
                    RowSpec::new(key!("input/tablet/active-area-position"), "Active area position")
                        .summary("Where the usable part of the tablet starts")
                        .unit(Unit::Suffix("mm")),
                    RowSpec::new(key!("input/tablet/active-area-size"), "Active area size")
                        .summary("The size of the usable part of the tablet; zero uses all of it")
                        .unit(Unit::Suffix("mm")),
                ],
            ),
            SectionSpec::new(
                "Pen",
                vec![
                    RowSpec::new(key!("input/tablettool/eraser-button-mode"), "Eraser button")
                        .summary("Use the pen's own eraser behaviour, or send a button event instead")
                        .control(widgets::int_choice(&[(0, "Pen's own behaviour"), (1, "Send a button event")])),
                    RowSpec::new(key!("input/tablettool/eraser-button-override"), "Eraser button code")
                        .summary("The button to send when the eraser sends a button event; 0 keeps the default")
                        .enabled_when(Condition::Equals(
                            KeyRef::new(key!("input/tablettool/eraser-button-mode")),
                            "1",
                        )),
                    RowSpec::new(key!("input/tablettool/pressure-range-min"), "Lowest pressure")
                        .summary("A negative value keeps the pen's own minimum"),
                    RowSpec::new(key!("input/tablettool/pressure-range-max"), "Highest pressure")
                        .summary("A negative value keeps the pen's own maximum"),
                ],
            ),
        ],
    }
}
