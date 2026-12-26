// hyper-shell, no QML counterpart: the page "Mouse and focus" (pointer, scrolling, how the pointer moves focus, per-device settings; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::{ControlKind, Unit};
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/mouse";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Mouse and focus",
        summary: "Pointer speed, scrolling, focus follows mouse",
        icon: "mouse",
        keywords: &["pointer", "cursor", "acceleration", "sensitivity", "scroll", "focus", "click", "device"],
        sections: vec![
            SectionSpec::new(
                "Pointer",
                vec![
                    RowSpec::new(key!("input/sensitivity"), "Pointer speed")
                        .summary("From -1 (slowest) to 1 (fastest); 0 is the device's own speed")
                        .keywords(&["sensitivity"]),
                    widgets::text_row(key!("input/accel-profile"), "Acceleration profile", widgets::text_default)
                        .summary("adaptive, flat, or custom followed by a step and its points")
                        .keywords(&["acceleration"]),
                    RowSpec::new(key!("input/force-no-accel"), "Turn off acceleration")
                        .summary("Force a one-to-one pointer movement"),
                    RowSpec::new(key!("input/left-handed"), "Left-handed")
                        .summary("Swap the left and right buttons"),
                    RowSpec::new(key!("input/rotation"), "Rotation")
                        .summary("Turn the device's movement clockwise")
                        .unit(Unit::Degrees),
                    RowSpec::new(key!("misc/middle-click-paste"), "Middle-click paste")
                        .summary("Paste the selection with the middle button"),
                ],
            ),
            SectionSpec::new(
                "Scrolling",
                vec![
                    RowSpec::new(key!("input/natural-scroll"), "Natural scrolling")
                        .summary("Content follows the finger or wheel instead of the scroll bar"),
                    RowSpec::new(key!("input/scroll-factor"), "Scroll speed")
                        .summary("A multiplier for mouse wheels and similar devices")
                        .control(ControlKind::spin_box(0.0, 100.0, 0.1, Unit::Factor)),
                    RowSpec::new(key!("input/scroll-method"), "Scroll method")
                        .summary("How a device scrolls; the default is the device's own")
                        .labels(&[
                            ("[[EMPTY]]", "Default"),
                            ("2fg", "Two fingers"),
                            ("edge", "Edge"),
                            ("on_button_down", "Button and movement"),
                            ("no_scroll", "No scrolling"),
                        ]),
                    RowSpec::new(key!("input/scroll-button"), "Scroll button")
                        .summary("The button that scrolls while held; 0 keeps the default"),
                    RowSpec::new(key!("input/scroll-button-lock"), "Lock the scroll button")
                        .summary("The button need not be held while scrolling"),
                    widgets::text_row(key!("input/scroll-points"), "Scroll acceleration points", widgets::text_default)
                        .summary("The acceleration curve of a custom profile"),
                    RowSpec::new(key!("input/emulate-discrete-scroll"), "Wheel steps from smooth scrolling")
                        .summary("Turn high-resolution scroll events into whole wheel steps")
                        .labels(&[
                            ("disable", "Never"),
                            ("non_standard", "For non-standard wheels"),
                            ("force_all", "Always"),
                        ]),
                    RowSpec::new(key!("input/off-window-axis-events"), "Scrolling outside the window")
                        .summary("What happens to scroll events just outside the focused window")
                        .labels(&[
                            ("ignore", "Ignore"),
                            ("send", "Send"),
                            ("clamp", "Clamp to the edge"),
                            ("warp", "Move the pointer"),
                        ]),
                ],
            ),
            SectionSpec::new(
                "Focus",
                vec![
                    RowSpec::new(key!("input/follow-mouse"), "Focus follows the pointer")
                        .summary("Whether moving the pointer moves keyboard focus")
                        .labels(&[
                            ("disabled", "Off, click to focus"),
                            ("follow", "On"),
                            ("detached", "Pointer only"),
                            ("separate", "Separate for pointer and keyboard"),
                        ])
                        .keywords(&["sloppy", "focus follows mouse"]),
                    RowSpec::new(key!("input/follow-mouse-threshold"), "Distance before focus follows")
                        .summary("How far the pointer must travel before the window under it takes focus")
                        .control(ControlKind::spin_box(0.0, 10000.0, 0.5, Unit::Px)),
                    RowSpec::new(key!("input/follow-mouse-shrink"), "Dead zone around windows")
                        .summary("Shrink the focus area of inactive windows so gaps do not change focus")
                        .unit(Unit::Px),
                    RowSpec::new(key!("input/mouse-refocus"), "Refocus on hover")
                        .summary("Off: focus changes only when the pointer crosses a window boundary"),
                    RowSpec::new(key!("input/focus-on-close"), "Focus after closing")
                        .summary("Which window gets focus when the focused one closes")
                        .labels(&[
                            ("next", "Next window"),
                            ("cursor", "Window under the pointer"),
                            ("mru", "Most recently used"),
                        ]),
                    RowSpec::new(key!("input/float-switch-override-focus"), "Focus after floating toggle")
                        .summary("Focus the window under the pointer when a window switches between tiled and floating")
                        .control(widgets::int_choice(&[
                            (0, "Keep focus"),
                            (1, "Tiled and floating switches"),
                            (2, "Also floating to floating"),
                        ])),
                    RowSpec::new(key!("input/special-fallthrough"), "Focus past the special workspace")
                        .summary("A special workspace with only floating windows does not block focusing the regular one"),
                    RowSpec::new(key!("input/swallow-focus-click"), "Swallow the focusing click")
                        .summary("The click that changes focus is not passed on to the window"),
                    RowSpec::new(key!("misc/mouse-move-focuses-monitor"), "Pointer moves focus between monitors")
                        .summary("Moving the pointer onto another monitor focuses it"),
                ],
            ),
            SectionSpec::new(
                "Per-device settings",
                vec![
                    RowSpec::new(key!("lists/devices"), "Devices")
                        .summary("Settings that apply to one device only, by its name")
                        .keywords(&["keyboard", "touchpad", "tablet", "per device"]),
                ],
            ),
        ],
    }
}
