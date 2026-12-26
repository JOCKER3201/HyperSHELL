// hyper-shell, no QML counterpart: the page "Layout" (which tiling layout is used and the options of each layout; docs/SETTINGS.md section 4.7).
//
// Owner: settings-pages-compositor.

use super::widgets;
use crate::controls::{ChoiceStyle, ControlKind, Unit};
use crate::page::{Condition, PageGroup, PageSpec, RowSpec, SectionSpec};
use crate::schema::KeyRef;

/// The page's id.
pub const ID: &str = "compositor/layout";

/// The page.
pub fn page() -> PageSpec {
    // Master's centre options matter only while the master area is centred.
    let centred = || Condition::Equals(KeyRef::new(key!("master/orientation")), "center");
    PageSpec {
        id: ID,
        group: PageGroup::Compositor,
        title: "Layout",
        summary: "Dwindle, master and scrolling layouts",
        icon: "dashboard",
        keywords: &["tiling", "dwindle", "master", "scrolling", "monocle", "split", "columns"],
        sections: vec![
            SectionSpec::new(
                "Layout",
                vec![
                    RowSpec::new(key!("general/layout"), "Tiling layout")
                        .summary("How windows are arranged on a workspace")
                        .control(ControlKind::choice(
                            &[
                                ("dwindle", "Dwindle"),
                                ("master", "Master"),
                                ("scrolling", "Scrolling"),
                                ("monocle", "Monocle"),
                            ],
                            ChoiceStyle::Menu,
                        ))
                        .keywords(&["tiling"]),
                    RowSpec::new(key!("layout/single-window-aspect-ratio"), "Single window shape")
                        .summary("The shape a lone window is held to; 0 and 0 leaves it filling the space"),
                    RowSpec::new(key!("layout/single-window-aspect-tolerance"), "Single window tolerance")
                        .summary("How far from that shape the window may be before the shape applies"),
                ],
            ),
            SectionSpec::new(
                "Dwindle",
                vec![
                    RowSpec::new(key!("dwindle/force-split"), "New window side")
                        .summary("Where a new window is placed in the split")
                        .labels(&[
                            ("follow_mouse", "Follow the pointer"),
                            ("left", "Left or top"),
                            ("right", "Right or bottom"),
                        ]),
                    RowSpec::new(key!("dwindle/preserve-split"), "Keep split direction")
                        .summary("The split does not change when the container changes shape"),
                    RowSpec::new(key!("dwindle/smart-split"), "Split by pointer position")
                        .summary("Choose the split direction from where the pointer is over the window"),
                    RowSpec::new(key!("dwindle/smart-resizing"), "Resize by pointer position")
                        .summary("The edge that moves depends on where the pointer is over the window"),
                    RowSpec::new(key!("dwindle/permanent-direction-override"), "Keep the preselected direction")
                        .summary("The preselected split direction stays after it is used"),
                    RowSpec::new(key!("dwindle/use-active-for-splits"), "Split the active window")
                        .summary("Split the active window instead of the one under the pointer"),
                    RowSpec::new(key!("dwindle/default-split-ratio"), "Split ratio")
                        .summary("The share the first window gets; 1 splits evenly"),
                    RowSpec::new(key!("dwindle/split-bias"), "Split ratio applies to")
                        .summary("Which window of a split receives the ratio")
                        .labels(&[("directional", "The window on the left or top"), ("current", "The current window")]),
                    RowSpec::new(key!("dwindle/split-width-multiplier"), "Wide split multiplier")
                        .summary("Scales the width when the layout decides how to split")
                        .unit(Unit::Factor),
                    RowSpec::new(key!("dwindle/special-scale-factor"), "Special workspace size")
                        .summary("Deprecated: use workspace rules for the same effect")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("dwindle/precise-mouse-move"), "Precise drop")
                        .summary("Dragging a window with the mouse drops it by where the pointer is"),
                ],
            ),
            SectionSpec::new(
                "Master",
                vec![
                    RowSpec::new(key!("master/orientation"), "Master area")
                        .summary("Where the master area sits")
                        .control(ControlKind::choice(
                            &[
                                ("left", "Left"),
                                ("right", "Right"),
                                ("top", "Top"),
                                ("bottom", "Bottom"),
                                ("center", "Centre"),
                            ],
                            ChoiceStyle::Menu,
                        )),
                    RowSpec::new(key!("master/mfact"), "Master size")
                        .summary("The share of the workspace the master area takes")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("master/new-status"), "New windows")
                        .summary("What a newly opened window becomes")
                        .control(ControlKind::choice(
                            &[
                                ("master", "Become the master"),
                                ("slave", "Join the stack"),
                                ("inherit", "Like the focused window"),
                            ],
                            ChoiceStyle::Menu,
                        )),
                    RowSpec::new(key!("master/new-on-top"), "New windows on top")
                        .summary("Place a new window at the top of the stack"),
                    RowSpec::new(key!("master/new-on-active"), "New window position")
                        .summary("Place a new window next to the focused one instead of by the setting above")
                        .control(ControlKind::choice(
                            &[
                                ("none", "By the setting above"),
                                ("before", "Before the focused window"),
                                ("after", "After the focused window"),
                            ],
                            ChoiceStyle::Menu,
                        )),
                    RowSpec::new(key!("master/allow-small-split"), "Extra masters side by side")
                        .summary("Additional master windows are split horizontally"),
                    RowSpec::new(key!("master/always-keep-position"), "Keep the master in place")
                        .summary("The master stays where it is configured when there is no stack"),
                    RowSpec::new(key!("master/focus-master-on-close"), "Focus the master on close")
                        .summary("Closing a window moves focus to the master"),
                    RowSpec::new(key!("master/slave-count-for-center-master"), "Stack size for a centred master")
                        .summary("The master is centred only with at least this many stack windows")
                        .enabled_when(centred()),
                    RowSpec::new(key!("master/center-master-fallback"), "Side when not centred")
                        .summary("Where the master goes while the stack is too small to centre it")
                        .control(ControlKind::choice(
                            &[
                                ("left", "Left"),
                                ("right", "Right"),
                                ("top", "Top"),
                                ("bottom", "Bottom"),
                            ],
                            ChoiceStyle::Menu,
                        ))
                        .enabled_when(centred()),
                    RowSpec::new(key!("master/center-ignores-reserved"), "Centre ignoring reserved areas")
                        .summary("Centre the master on the monitor, not on the space panels leave free")
                        .enabled_when(centred()),
                    RowSpec::new(key!("master/smart-resizing"), "Resize by pointer position")
                        .summary("The edge that moves depends on where the pointer is over the window"),
                    RowSpec::new(key!("master/drop-at-cursor"), "Drop at the pointer")
                        .summary("A dragged window is placed where the pointer is"),
                    RowSpec::new(key!("master/special-scale-factor"), "Special workspace size")
                        .summary("Deprecated: use workspace rules for the same effect")
                        .unit(Unit::Fraction),
                ],
            ),
            SectionSpec::new(
                "Scrolling",
                vec![
                    RowSpec::new(key!("scrolling/direction"), "Direction")
                        .summary("The way new windows appear and the layout scrolls")
                        .control(ControlKind::choice(
                            &[("right", "Right"), ("left", "Left"), ("down", "Down"), ("up", "Up")],
                            ChoiceStyle::Menu,
                        )),
                    RowSpec::new(key!("scrolling/column-width"), "Column width")
                        .summary("The width a new column starts with")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("scrolling/explicit-column-widths"), "Column width steps")
                        .summary("Widths to cycle through when resizing, as comma-separated fractions"),
                    RowSpec::new(key!("scrolling/fullscreen-on-one-column"), "Fill the screen with one column")
                        .summary("A single column on a workspace spans the whole screen"),
                    RowSpec::new(key!("scrolling/focus-fit-method"), "Bring focus into view")
                        .summary("How a focused column is brought on screen")
                        .labels(&[("center", "Centre it"), ("fit", "Fit it")]),
                    RowSpec::new(key!("scrolling/follow-focus"), "Follow focus")
                        .summary("Whether focus moves the strip of columns")
                        .control(widgets::int_choice(&[
                            (0, "Never"),
                            (1, "Focus may; clicks always"),
                            (2, "Focus may"),
                        ])),
                    RowSpec::new(key!("scrolling/follow-min-visible"), "Visible part needed")
                        .summary("How much of a focused window must be on screen before the strip stops following")
                        .unit(Unit::Fraction),
                    RowSpec::new(key!("scrolling/wrap-focus"), "Wrap focus around")
                        .summary("Moving focus past the last column continues at the first"),
                    RowSpec::new(key!("scrolling/wrap-swapcol"), "Wrap column moves")
                        .summary("Moving a column past the end continues at the other end"),
                ],
            ),
        ],
    }
}
