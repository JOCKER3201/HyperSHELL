// hyper-shell, no QML counterpart: the page "Touchpad" (tapping, scrolling, typing, orientation; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/touchpad";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Touchpad",
        summary: "Tapping, scrolling, palm rejection",
        icon: "touchpad_mouse",
        keywords: &["trackpad", "tap", "click", "scroll", "gesture", "palm"],
        sections: vec![
            SectionSpec::new(
                "Tapping and clicking",
                vec![
                    RowSpec::new(key!("input/touchpad/tap-to-click"), "Tap to click")
                        .summary("One, two and three finger taps click left, right and middle"),
                    RowSpec::new(key!("input/touchpad/tap-button-map"), "Tap button order")
                        .summary("Which button two and three finger taps press")
                        .labels(&[
                            ("[[EMPTY]]", "Default"),
                            ("lrm", "Left, right, middle"),
                            ("lmr", "Left, middle, right"),
                        ]),
                    RowSpec::new(key!("input/touchpad/tap-and-drag"), "Tap and drag")
                        .summary("Tap, then touch again and move to drag"),
                    RowSpec::new(key!("input/touchpad/drag-lock"), "Drag lock")
                        .summary("Keep dragging after lifting the finger")
                        .control(widgets::int_choice(&[
                            (0, "Off"),
                            (1, "On, ends after a short time"),
                            (2, "On, ends with a tap"),
                        ])),
                    RowSpec::new(key!("input/touchpad/drag-3fg"), "Multi-finger drag")
                        .summary("Drag with three or four fingers")
                        .labels(&[
                            ("disable", "Off"),
                            ("3_finger", "Three fingers"),
                            ("4_finger", "Four fingers"),
                        ]),
                    RowSpec::new(
                        key!("input/touchpad/clickfinger-behavior"),
                        "Click by finger count",
                    )
                    .summary("A press with one, two or three fingers clicks left, right or middle"),
                    RowSpec::new(
                        key!("input/touchpad/middle-button-emulation"),
                        "Middle click from both buttons",
                    )
                    .summary("Pressing left and right together counts as a middle click"),
                ],
            ),
            SectionSpec::new(
                "Scrolling",
                vec![
                    RowSpec::new(key!("input/touchpad/natural-scroll"), "Natural scrolling")
                        .summary("Content follows the fingers"),
                    RowSpec::new(key!("input/touchpad/scroll-factor"), "Scroll speed")
                        .summary("A multiplier for the scroll distance")
                        .control(ControlKind::spin_box(0.0, 100.0, 0.1, Unit::Factor)),
                ],
            ),
            SectionSpec::new(
                "While typing",
                vec![
                    RowSpec::new(
                        key!("input/touchpad/disable-while-typing"),
                        "Pause while typing",
                    )
                    .summary("Ignore the touchpad while keys are being pressed"),
                ],
            ),
            SectionSpec::new(
                "Orientation",
                vec![
                    RowSpec::new(key!("input/touchpad/flip-x"), "Flip horizontally")
                        .summary("Invert the horizontal movement"),
                    RowSpec::new(key!("input/touchpad/flip-y"), "Flip vertically")
                        .summary("Invert the vertical movement"),
                ],
            ),
        ],
    }
}
