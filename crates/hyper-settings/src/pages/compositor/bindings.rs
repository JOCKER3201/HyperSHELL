// hyper-shell, no QML counterpart: the page "Key bindings" (the bindings, how they trigger, focus movement, dragging, input capture; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::Unit;
use crate::page::{PageGroup, PageSpec, RowSpec, SectionSpec};

/// The page's id.
pub const ID: &str = "compositor/bindings";

/// The page.
pub fn page() -> PageSpec {
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Key bindings",
        summary: "Shortcuts and how they trigger",
        icon: "keyboard_command_key",
        keywords: &["shortcut", "hotkey", "bind", "mouse bind", "submap", "dispatcher"],
        sections: vec![
            SectionSpec::new(
                "Bindings",
                vec![
                    RowSpec::new(key!("lists/binds"), "Key bindings")
                        .summary("Keys and mouse buttons, and the action each one runs")
                        .keywords(&["shortcut", "hotkey"]),
                ],
            ),
            SectionSpec::new(
                "Triggering",
                vec![
                    RowSpec::new(key!("binds/pass-mouse-when-bound"), "Pass the mouse to apps")
                        .summary("Mouse events still reach apps after a binding has run"),
                    RowSpec::new(key!("binds/scroll-event-delay"), "Scroll delay")
                        .summary("How long after a scroll event another may trigger a binding")
                        .unit(Unit::Ms),
                    RowSpec::new(key!("binds/disable-keybind-grabbing"), "Ignore apps that grab keys")
                        .summary("Apps cannot turn the compositor's bindings off"),
                ],
            ),
            SectionSpec::new(
                "Moving focus",
                vec![
                    RowSpec::new(key!("binds/focus-preferred-method"), "Finding the next window")
                        .summary("How a direction picks among several candidate windows")
                        .control(widgets::int_choice(&[
                            (0, "Most recently used first"),
                            (1, "Longest shared edge first"),
                        ])),
                    RowSpec::new(key!("binds/direction-monitor-fallback"), "Continue on the next monitor")
                        .summary("Moving focus or a window past the edge goes to the next monitor"),
                    RowSpec::new(key!("binds/movefocus-cycles-fullscreen"), "Cycle fullscreen windows")
                        .summary("Moving focus from a fullscreen window cycles through the others"),
                    RowSpec::new(key!("binds/movefocus-cycles-groupfirst"), "Cycle a group first")
                        .summary("Moving focus from a grouped window goes through its group first"),
                ],
            ),
            SectionSpec::new(
                "Dragging",
                vec![
                    RowSpec::new(key!("binds/drag-threshold"), "Drag distance")
                        .summary("How far the pointer moves before a drag starts; 0 starts at once")
                        .unit(Unit::Px),
                    RowSpec::new(key!("binds/drag-center-window"), "Centre on the pointer")
                        .summary("A tiled or fullscreen window dragged out centres on the pointer when it floats"),
                ],
            ),
            SectionSpec::new(
                "Groups and fullscreen",
                vec![
                    RowSpec::new(key!("binds/ignore-group-lock"), "Ignore group locks")
                        .summary("Moving windows into and out of groups works on locked groups"),
                    RowSpec::new(key!("binds/allow-pin-fullscreen"), "Fullscreen for pinned windows")
                        .summary("Pinned windows may go fullscreen and are pinned again afterwards"),
                    RowSpec::new(key!("binds/client-fs-uses-layout-handler"), "Apps' fullscreen follows the layout")
                        .summary("Off: fullscreen requested by an app uses the default fullscreen handling"),
                ],
            ),
            SectionSpec::new(
                "Input capture",
                vec![
                    RowSpec::new(key!("input-capture/capture-modifiers"), "Capture modifier keys")
                        .summary("Modifier keys are sent to the capturing program as well"),
                    RowSpec::new(key!("input-capture/enforce-barriers"), "Reject invalid barriers")
                        .summary("A program that sends an invalid barrier gets a protocol error"),
                ],
            ),
        ],
    }
}
