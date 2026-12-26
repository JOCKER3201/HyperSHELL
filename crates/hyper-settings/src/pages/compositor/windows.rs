// hyper-shell, no QML counterpart: the page "Windows and groups" (focus rules, floating windows, swallowing, unresponsive apps, layer surfaces, groups and their bars, window and layer rules; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::{on, widgets};
use crate::controls::{ControlKind, Unit};
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::ColorEncoding;

/// The page's id.
pub const ID: &str = "compositor/windows";

/// The colour control of the group bar's text colours whose default -1 means "unset": Hyprland 0.57.2's
/// CHyprGroupBarDecoration.cpp then uses another of the text colours. Their descriptions do not mention -1, so the
/// automatic control (section 9.2) would offer no way back to it.
fn unset_color() -> ControlKind {
    ControlKind::Color {
        encoding: ColorEncoding::Argb,
        allow_unset: true,
    }
}

/// The page.
pub fn page() -> PageSpec {
    let swallowing = || on(key!("misc/enable-swallow"));
    let responsive = || on(key!("misc/enable-anr-dialog"));
    let bar = || on(key!("group/groupbar/enabled"));
    let bar_text = || Condition::All(vec![bar(), on(key!("group/groupbar/render-titles"))]);
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Windows and groups",
        summary: "Focus, floating, groups, rules",
        icon: "select_window",
        keywords: &["tabs", "tabbed", "swallow", "terminal", "rule", "float", "fullscreen", "layer"],
        sections: vec![
            SectionSpec::new(
                "Focus",
                vec![
                    RowSpec::new(key!("misc/focus-on-activate"), "Focus windows that ask for it")
                        .summary("A window that requests attention takes focus"),
                    RowSpec::new(key!("misc/on-focus-under-fullscreen"), "Focus request over fullscreen")
                        .summary("What happens when a tiled window asks for focus while another is fullscreen or maximised")
                        .labels(&[
                            ("ignore", "Ignore it"),
                            ("take_over", "Take over the screen"),
                            ("exit_fullscreen", "End fullscreen"),
                        ]),
                    RowSpec::new(key!("general/no-focus-fallback"), "No fallback focus")
                        .summary("Moving focus in a direction with no window there does nothing"),
                    RowSpec::new(key!("general/modal-parent-blocking"), "Block parents of dialogs")
                        .summary("The parent of a modal dialog cannot be used while it is open"),
                    RowSpec::new(key!("misc/always-follow-on-dnd"), "Focus follows drag and drop")
                        .summary("The pointer moves focus while something is being dragged"),
                ],
            ),
            SectionSpec::new(
                "Floating windows",
                vec![
                    RowSpec::new(key!("misc/new-float-force-onscreen"), "Keep new windows on screen")
                        .summary("Where a new floating window may be placed")
                        .control(widgets::int_choice(&[
                            (0, "Anywhere"),
                            (1, "Partly on screen"),
                            (2, "Fully on screen"),
                        ])),
                    RowSpec::new(key!("misc/float-force-onscreen"), "Keep floating windows on screen")
                        .summary("Where an existing floating window may be moved")
                        .control(widgets::int_choice(&[
                            (0, "Anywhere"),
                            (1, "Partly on screen"),
                            (2, "Fully on screen"),
                        ])),
                    RowSpec::new(key!("misc/size-limits-tiled"), "Size limits for tiled windows")
                        .summary("Minimum and maximum size rules also apply to tiled windows"),
                ],
            ),
            SectionSpec::new(
                "Fullscreen",
                vec![
                    RowSpec::new(key!("misc/exit-window-retains-fullscreen"), "After closing a fullscreen window")
                        .summary("Whether the next window to get focus goes fullscreen too")
                        .labels(&[
                            ("disable", "No"),
                            ("enable", "Yes"),
                            ("only_when_grouped", "Only in a group"),
                            ("only_when_nongrouped", "Only outside a group"),
                        ]),
                ],
            ),
            SectionSpec::new(
                "Swallowing",
                vec![
                    RowSpec::new(key!("misc/enable-swallow"), "Swallow windows")
                        .summary("A program started from a terminal replaces the terminal's window while it runs"),
                    widgets::text_row(key!("misc/swallow-regex"), "Terminals that swallow", widgets::text_none)
                        .summary("A regular expression matching the window classes that may be swallowed")
                        .enabled_when(swallowing()),
                    widgets::text_row(key!("misc/swallow-exception-regex"), "Windows never swallowed", widgets::text_none)
                        .summary("A regular expression matching the window titles that are left alone")
                        .enabled_when(swallowing()),
                ],
            ),
            SectionSpec::new(
                "Unresponsive apps",
                vec![
                    RowSpec::new(key!("misc/enable-anr-dialog"), "Warn about unresponsive apps")
                        .summary("Show a dialog when an app stops responding"),
                    RowSpec::new(key!("misc/anr-missed-pings"), "Missed checks before warning")
                        .summary("How many unanswered checks make an app count as unresponsive")
                        .enabled_when(responsive()),
                ],
            ),
            SectionSpec::new(
                "Layer surfaces",
                vec![
                    RowSpec::new(key!("layers/layers-hog-keyboard-focus"), "Layers keep keyboard focus")
                        .summary("Layers that take keyboard input keep it when the pointer moves"),
                    RowSpec::new(key!("misc/layers-hog-keyboard-focus"), "Layers keep keyboard focus (old setting)")
                        .summary("Deprecated: the setting above replaces it"),
                    RowSpec::new(key!("layers/new-top-layers-over-fullscreen"), "New top layers over fullscreen")
                        .summary("New top layers may draw over a fullscreen window; existing ones are hidden either way"),
                ],
            ),
            SectionSpec::new(
                "Groups",
                vec![
                    RowSpec::new(key!("group/auto-group"), "Group new windows")
                        .summary("A new window joins the focused group"),
                    RowSpec::new(key!("group/insert-after-current"), "Insert after the current window")
                        .summary("New windows in a group go after the current one, not at the end"),
                    RowSpec::new(key!("group/focus-removed-window"), "Focus a window taken out")
                        .summary("The window just moved out of a group gets focus"),
                    RowSpec::new(key!("group/drag-into-group"), "Dragging into a group")
                        .summary("Dropping a window on an unlocked group merges them")
                        .labels(&[
                            ("disabled", "Off"),
                            ("enabled", "Anywhere on the group"),
                            ("only_into_groupbar", "Only on the group bar"),
                        ]),
                    RowSpec::new(key!("group/merge-groups-on-drag"), "Merge groups by dragging")
                        .summary("A group can be dragged into another one"),
                    RowSpec::new(key!("group/merge-groups-on-groupbar"), "Merge groups on the group bar")
                        .summary("A group dragged onto another one's bar merges with it"),
                    RowSpec::new(key!("group/merge-floated-on-tiled-groupbar"), "Merge floating windows")
                        .summary("A floating window dragged onto a tiled group's bar joins it"),
                    RowSpec::new(key!("group/group-on-movetoworkspace"), "Group when moved to a workspace")
                        .summary("A window moved to a workspace joins that workspace's only unlocked group"),
                    RowSpec::new(key!("group/col-border-active"), "Border of the active group"),
                    RowSpec::new(key!("group/col-border-inactive"), "Border of inactive groups"),
                    RowSpec::new(key!("group/col-border-locked-active"), "Border of the active locked group"),
                    RowSpec::new(key!("group/col-border-locked-inactive"), "Border of inactive locked groups"),
                ],
            ),
            SectionSpec::new(
                "Group bar",
                vec![
                    RowSpec::new(key!("group/groupbar/enabled"), "Group bars")
                        .summary("Show a bar with a tab for each window of a group"),
                    RowSpec::new(key!("group/groupbar/disable-when-only"), "Hide for single windows")
                        .summary("No bar on a group that has only one window")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/stacked"), "Stack the tabs")
                        .summary("Draw the tabs one above the other")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/height"), "Height")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/priority"), "Decoration priority")
                        .summary("Where the bar sits among the other window decorations")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/scrolling"), "Scroll to switch")
                        .summary("Scrolling over the bar changes the active window")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/middle-click-close"), "Middle-click to close")
                        .summary("Middle-clicking a tab closes its window")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/blur"), "Blur behind the bar")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/indicator-height"), "Indicator height")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/indicator-gap"), "Indicator gap")
                        .summary("Space between the indicator and the title")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/col-active"), "Active tab")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/col-inactive"), "Inactive tabs")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/col-locked-active"), "Active tab, locked group")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/col-locked-inactive"), "Inactive tabs, locked group")
                        .enabled_when(bar()),
                ],
            ),
            SectionSpec::new(
                "Group bar titles",
                vec![
                    RowSpec::new(key!("group/groupbar/render-titles"), "Show titles")
                        .enabled_when(bar()),
                    widgets::text_row(key!("group/groupbar/font-family"), "Font", widgets::text_default)
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/font-size"), "Font size")
                        .unit(Unit::Px)
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/font-weight-active"), "Weight of the active title")
                        .summary("From 100 (thin) to 1000 (heavy)")
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/font-weight-inactive"), "Weight of inactive titles")
                        .summary("From 100 (thin) to 1000 (heavy)")
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-color"), "Text colour")
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-color-inactive"), "Text colour, inactive")
                        .summary("Unset: the text colour")
                        .control(unset_color())
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-color-locked-active"), "Text colour, active locked")
                        .summary("Unset: the text colour")
                        .control(unset_color())
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-color-locked-inactive"), "Text colour, inactive locked")
                        .summary("Unset: the inactive text colour")
                        .control(unset_color())
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-offset"), "Vertical offset")
                        .unit(Unit::Px)
                        .enabled_when(bar_text()),
                    RowSpec::new(key!("group/groupbar/text-padding"), "Horizontal padding")
                        .unit(Unit::Px)
                        .enabled_when(bar_text()),
                ],
            ),
            SectionSpec::new(
                "Group bar shape",
                vec![
                    RowSpec::new(key!("group/groupbar/rounding"), "Corner radius")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/rounding-power"), "Corner shape")
                        .summary("2 is a circle; higher values are squarer")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/round-only-edges"), "Round only the bar's ends")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gradients"), "Gradients")
                        .summary("Draw a gradient behind each title")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gradient-rounding"), "Gradient corner radius")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gradient-rounding-power"), "Gradient corner shape")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gradient-round-only-edges"), "Round only the gradient's ends")
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gaps-out"), "Gap to the window")
                        .summary("Space between the gradients and the window")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/gaps-in"), "Gap between gradients")
                        .unit(Unit::Px)
                        .enabled_when(bar()),
                    RowSpec::new(key!("group/groupbar/keep-upper-gap"), "Keep the upper gap")
                        .summary("Leave space above the gradients")
                        .enabled_when(bar()),
                ],
            ),
            SectionSpec::new(
                "Rules",
                vec![
                    RowSpec::new(key!("lists/window-rules"), "Window rules")
                        .summary("Effects applied to windows that match, such as floating or opacity")
                        .keywords(&["float", "opacity", "size", "workspace", "match"]),
                    RowSpec::new(key!("lists/layer-rules"), "Layer rules")
                        .summary("Effects applied to panels, overlays and other layer surfaces that match")
                        .keywords(&["blur", "animation", "panel"]),
                ],
            ),
        ],
    }
}
