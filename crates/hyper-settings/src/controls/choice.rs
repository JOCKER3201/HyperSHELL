// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/Widgets/SettingsDropdownRow.qml and SettingsButtonGroupRow.qml
//   (and DCommon/Widgets/DDropdown.qml, DButtonGroup.qml)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a choice as a dropdown (its menu in the overlay) or DMS's button group: separate filled pill buttons at their
// natural widths, at the row's end, or under the row's texts and centred when the row is narrow
// (`Placement::Adaptive`, SettingsButtonGroupRow's `compact`). Not ported: the radius and colour animations, the
// arrow keys between the buttons, the compact window sizes (the window is never narrower than 500 dp, above DMS's
// 480 dp breakpoint) and right-to-left mirroring. The dropdown is kept from the build of 26 December (its choice.rs).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk::text::Elide;
use hypertk::{HAlign, Item, Memo, Prop, Rectangle, VAlign};

use super::parts::{Interaction, Parts, clickable};
use super::{ChoiceOption, Control, ControlContext, Placement};

/// How a choice shows (DMS `DDropdown` or `DButtonGroup`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceStyle {
    /// The current label and a dropdown arrow at the row's end; a tap opens a menu.
    Menu,
    /// DMS's button group: separate pill buttons, at the row's end or under its texts when the row is narrow.
    Segmented,
}
use crate::data::BoundValue;
use crate::frame::overlay::Overlay;
use crate::style;
use crate::theme::{Theme, roles};

/// The current option's index, `None` when the value is none of them.
/// What a dropdown shows for a number none of its choices has.
pub const CUSTOM_LABEL: &str = "Custom";

fn index_of(options: &[ChoiceOption], value: &Variant) -> Option<usize> {
    options.iter().position(|option| option.value == *value)
}

/// One of several values: an exposed dropdown menu or segmented buttons.
pub struct ChoiceControl {
    root: Item,
    style: ChoiceStyle,
    value: BoundValue,
    options: Vec<ChoiceOption>,
    enabled: Memo<bool>,
    overlay: Rc<Overlay>,
    text: Memo<String>,
    segments: Vec<Item>,
    /// Whether the row has put the button group under its texts.
    compact: Prop<bool>,
}

impl ChoiceControl {
    /// Builds the control on the context's key.
    pub fn new(
        context: &ControlContext,
        options: Vec<ChoiceOption>,
        style: ChoiceStyle,
    ) -> Rc<ChoiceControl> {
        let kit = context.parts();
        let current = {
            let (value, options) = (context.value.value(), options.clone());
            Memo::new(move || index_of(&options, &value.get()))
        };
        let text = {
            let (value, options, current) =
                (context.value.value(), options.clone(), current.clone());
            Memo::new(move || match current.get() {
                Some(index) => options[index].label.clone(),
                // A value none of the choices has (set by another program or page): a name shows as itself, a
                // number as "Custom" (docs/SETTINGS.md section 6.4).
                None => match value.get() {
                    Variant::String(text) => text,
                    _ => CUSTOM_LABEL.to_owned(),
                },
            })
        };
        let compact = Prop::new(false);
        let (root, segments) = match style {
            ChoiceStyle::Menu => (menu_button(&kit, context, text.clone()), Vec::new()),
            ChoiceStyle::Segmented => segmented(&kit, context, &options, current.clone(), &compact),
        };
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let control = Rc::new(ChoiceControl {
            root: root.clone(),
            style,
            value: context.value.clone(),
            options,
            enabled: context.enabled.clone(),
            overlay: context.page.overlay.clone(),
            text,
            segments: segments
                .iter()
                .map(|segment| segment.item.clone())
                .collect(),
            compact,
        });
        match style {
            ChoiceStyle::Menu => {
                let interaction = clickable(&root, Some(context.enabled.clone()));
                kit.state_layer(&root, roles::ON_SURFACE, &interaction);
                let weak = Rc::downgrade(&control);
                interaction
                    .clicked
                    .connect(move |()| {
                        if let Some(control) = weak.upgrade() {
                            control.open_menu();
                        }
                    })
                    .detach();
            }
            ChoiceStyle::Segmented => {
                for (index, segment) in segments.iter().enumerate() {
                    let weak = Rc::downgrade(&control);
                    segment
                        .interaction
                        .clicked
                        .connect(move |()| {
                            if let Some(control) = weak.upgrade() {
                                control.pick(index);
                            }
                        })
                        .detach();
                }
            }
        }
        let accessible = root.accessible();
        accessible.name.set(context.label.clone());
        match style {
            ChoiceStyle::Menu => {
                accessible.role.set(Role::Button);
                accessible.states.set(States::EXPANDABLE);
            }
            ChoiceStyle::Segmented => accessible.role.set(Role::TabList),
        }
        {
            let text = control.text.clone();
            accessible.value.bind(move || Some(text.get()));
        }
        control
    }

    /// Writes option `index`.
    fn pick(&self, index: usize) {
        if !self.enabled.get_untracked() {
            return;
        }
        if let Some(option) = self.options.get(index)
            && let Err(error) = self.value.set(option.value.clone())
        {
            log::debug!("settings: {}: {error}", self.value.info().key.path());
        }
    }

    /// Opens the menu of the options under the control.
    fn open_menu(self: &Rc<Self>) {
        if !self.enabled.get_untracked() {
            return;
        }
        let labels = self.options.iter().map(|o| o.label.clone()).collect();
        let selected = index_of(&self.options, &self.value.value().get_untracked());
        let weak = Rc::downgrade(self);
        self.overlay.menu(
            &self.root,
            labels,
            selected,
            Box::new(move |index| {
                if let Some(control) = weak.upgrade() {
                    control.pick(index);
                }
            }),
        );
    }
}

/// The exposed dropdown: the current label and `arrow_drop_down` (48 dp high, radius 4).
fn menu_button(kit: &Parts, context: &ControlContext, text: Memo<String>) -> Item {
    let root = Rectangle::new();
    kit.bind_color(&root.color, crate::theme::Surface::Control.role(), None);
    kit.bind_shape(&root, style::FIELD_RADIUS);
    kit.bind_px(&root.implicit_height, style::FIELD_HEIGHT);
    let label = kit.text(style::LABEL_LARGE, roles::ON_SURFACE_VARIANT, "");
    root.add_child(&label);
    label.text.bind(move || text.get());
    label.elide.set(Elide::End);
    label.vertical_alignment.set(VAlign::Center);
    label.horizontal_alignment.set(HAlign::Right);
    let arrow = kit.style.icon("arrow_drop_down", style::ICON_SIZE);
    root.add_child(&arrow);
    kit.bind_color(&arrow.color, roles::ON_SURFACE_VARIANT, None);
    arrow
        .anchors()
        .vertical_center(Some(root.vertical_center()));
    {
        let (width, own, eight) = (root.width.clone(), arrow.width.clone(), kit.px(8.0));
        arrow.x.bind(move || width.get() - own.get() - eight.get());
    }
    {
        let (natural, max) = (label.implicit_width.clone(), kit.px(240.0));
        let (twelve, arrow_width) = (kit.px(12.0), kit.px(style::ICON_SIZE + 12.0));
        root.implicit_width
            .bind(move || natural.get().min(max.get()) + twelve.get() + arrow_width.get());
    }
    {
        let twelve = kit.px(12.0);
        label.x.bind(move || twelve.get());
    }
    {
        let (width, twelve, arrow_width) = (
            root.width.clone(),
            kit.px(12.0),
            kit.px(style::ICON_SIZE + 12.0),
        );
        label
            .width
            .bind(move || (width.get() - twelve.get() - arrow_width.get()).max(0.0));
    }
    {
        let height = root.height.clone();
        label.height.bind(move || height.get());
    }
    let _ = context;
    root.item.clone()
}

/// One button of DMS's button group, with what the control needs of it.
struct Segment {
    item: Item,
    interaction: Interaction,
}

/// DMS `DButtonGroup` (size medium, single selection, the check on the selected button): separate filled pill
/// buttons 40 dp high, 2 dp apart, each at its natural width (its label, 16 dp padding on each side, at least 64 dp;
/// the selected one adds the 16 dp check and an 8 dp gap); unselected `secondaryContainer` with
/// `onSecondaryContainer` content, selected `primary` with `onPrimary` content; disabled `onSurface` at 10 % with
/// content at 38 %. The outer corners are round; the joined corners 8 dp, round on the selected button and 4 dp while
/// pressed (DMS's shape morph). The control's implicit width is the group's natural width. While the row has put it
/// under its texts (compact), each button is capped to an equal share of the width (`_segmentCap`, labels elided) and
/// the group is centred in it.
fn segmented(
    kit: &Parts,
    context: &ControlContext,
    options: &[ChoiceOption],
    current: Memo<Option<usize>>,
    compact: &Prop<bool>,
) -> (Item, Vec<Segment>) {
    let root = Item::new();
    kit.bind_px(&root.implicit_height, style::BUTTON_HEIGHT);
    let count = options.len();
    let enabled = context.enabled.clone();
    let spacing = kit.px(style::BUTTON_GROUP_SPACING);
    let padding = kit.px(style::BUTTON_GROUP_PADDING);
    let min_width = kit.px(style::BUTTON_GROUP_MIN_WIDTH);
    let check_gap = kit.px(style::BUTTON_GROUP_CHECK_GAP);
    // `_segmentCap`: an equal share of the width less `spacingXS`, only while compact.
    let cap: Memo<f32> = {
        let (compact, width, spacing, xs) = (
            compact.clone(),
            root.width.clone(),
            spacing.clone(),
            kit.px(style::SPACING_XS),
        );
        Memo::new(move || {
            if !compact.get() || count == 0 {
                return -1.0;
            }
            (width.get() - spacing.get() * (count - 1) as f32) / count as f32 - xs.get()
        })
    };
    let mut segments = Vec::new();
    let mut naturals: Vec<Memo<f32>> = Vec::new();
    let mut widths: Vec<Memo<f32>> = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let segment = Rectangle::new();
        root.add_child(&segment);
        segment.set_debug_name("segment");
        {
            let height = root.height.clone();
            segment.height.bind(move || height.get());
        }
        let selected = {
            let current = current.clone();
            Memo::new(move || current.get() == Some(index))
        };
        let check = kit.style.icon("check", style::BUTTON_GROUP_CHECK);
        check.set_debug_name("check");
        let label = kit.text(
            style::LABEL_LARGE,
            roles::ON_SECONDARY_CONTAINER,
            &option.label,
        );
        label.set_debug_name("label");
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        label.horizontal_alignment.set(HAlign::Left);
        // The width the check takes (with its gap) while shown.
        let icons: Memo<f32> = {
            let (selected, size, gap) = (selected.clone(), check.width.clone(), check_gap.clone());
            Memo::new(move || {
                if selected.get() {
                    size.get() + gap.get()
                } else {
                    0.0
                }
            })
        };
        // `naturalWidth`: the content with the label's advance rounded up, the padding, at least the minimum.
        let natural: Memo<f32> = {
            let (icons, text, padding, min) = (
                icons.clone(),
                label.implicit_width.clone(),
                padding.clone(),
                min_width.clone(),
            );
            Memo::new(move || {
                (icons.get() + text.get().ceil() + 2.0 * padding.get()).max(min.get())
            })
        };
        // `baseWidth`: natural, capped while compact (never below the minimum).
        let width: Memo<f32> = {
            let (natural, cap, min) = (natural.clone(), cap.clone(), min_width.clone());
            Memo::new(move || {
                let cap = cap.get();
                if cap > 0.0 {
                    natural.get().min(cap.max(min.get()))
                } else {
                    natural.get()
                }
            })
        };
        {
            let width = width.clone();
            segment.width.bind(move || width.get());
        }
        // The colours.
        let content: Memo<Color> = {
            let (enabled, selected) = (enabled.clone(), selected.clone());
            let (on_primary, on_container, on_surface) = (
                kit.theme.color(roles::ON_PRIMARY),
                kit.theme.color(roles::ON_SECONDARY_CONTAINER),
                kit.theme.color(roles::ON_SURFACE),
            );
            Memo::new(move || {
                if !enabled.get() {
                    Theme::with_alpha(on_surface.get(), style::DISABLED_CONTENT)
                } else if selected.get() {
                    on_primary.get()
                } else {
                    on_container.get()
                }
            })
        };
        {
            let (enabled, selected) = (enabled.clone(), selected.clone());
            let (primary, container, on_surface) = (
                kit.theme.color(roles::PRIMARY),
                kit.theme.color(roles::SECONDARY_CONTAINER),
                kit.theme.color(roles::ON_SURFACE),
            );
            segment.color.bind(move || {
                if !enabled.get() {
                    Theme::with_alpha(on_surface.get(), 0.10)
                } else if selected.get() {
                    primary.get()
                } else {
                    container.get()
                }
            });
        }
        let interaction = clickable(&segment, Some(enabled.clone()));
        // The corners: outer ones round, joined ones by the selection and the press.
        let outer: Memo<f32> = {
            let (width, height, shape) = (
                segment.width.clone(),
                segment.height.clone(),
                kit.shape().clone(),
            );
            Memo::new(move || shape.pill(f64::from(width.get().min(height.get()).max(0.0))) as f32)
        };
        // Where two segments meet: the group's inner corners (half of them while pressed); the designed 8 and 4 dp
        // while the rounding is unknown.
        let (group_inner, shape) = (
            kit.group_inner(&segment.width, &segment.height),
            kit.shape().clone(),
        );
        let join: Memo<f32> = {
            let (outer, selected, pressed) =
                (outer.clone(), selected.clone(), interaction.pressed.clone());
            let (inner, pressed_inner) = (kit.px(style::RADIUS_S), kit.px(style::RADIUS_XS));
            Memo::new(move || {
                let known = shape.is_known();
                if pressed.get() {
                    if known {
                        group_inner.get() / 2.0
                    } else {
                        pressed_inner.get().min(outer.get())
                    }
                } else if selected.get() {
                    outer.get()
                } else if known {
                    group_inner.get().min(outer.get())
                } else {
                    inner.get().min(outer.get())
                }
            })
        };
        let left: Memo<f32> = {
            let (outer, join) = (outer.clone(), join.clone());
            Memo::new(move || if index == 0 { outer.get() } else { join.get() })
        };
        let right: Memo<f32> = {
            let (outer, join) = (outer.clone(), join.clone());
            Memo::new(move || {
                if index + 1 == count {
                    outer.get()
                } else {
                    join.get()
                }
            })
        };
        let layer = kit.state_layer(&segment, roles::ON_SURFACE, &interaction);
        for target in [&segment, &layer] {
            let (l, r) = (left.clone(), right.clone());
            target.top_left_radius.bind(move || l.get());
            let l = left.clone();
            target.bottom_left_radius.bind(move || l.get());
            target.top_right_radius.bind(move || r.get());
            let r = right.clone();
            target.bottom_right_radius.bind(move || r.get());
        }
        {
            let (content, opacity) = (content.clone(), interaction.layer_opacity());
            layer
                .color
                .bind(move || Theme::with_alpha(content.get(), opacity.get()));
        }
        // The content: the check (selected only) and the label, centred together in the button.
        segment.add_child(&check);
        segment.add_child(&label);
        {
            let on_check = content.clone();
            check.color.bind(move || on_check.get());
            let on_label = content.clone();
            label.color.bind(move || on_label.get());
        }
        {
            let selected = selected.clone();
            check.visible.bind(move || selected.get());
        }
        check
            .anchors()
            .vertical_center(Some(segment.vertical_center()));
        // The label's width: its advance, or what a capped button leaves for it.
        let label_width: Memo<f32> = {
            let (text, cap, min, padding, icons) = (
                label.implicit_width.clone(),
                cap.clone(),
                min_width.clone(),
                padding.clone(),
                icons.clone(),
            );
            Memo::new(move || {
                let cap = cap.get();
                if cap > 0.0 {
                    let room = cap.max(min.get()) - 2.0 * padding.get() - icons.get();
                    text.get().min(room.max(0.0))
                } else {
                    text.get()
                }
            })
        };
        let content_x: Memo<f32> = {
            let (width, icons, label_width) = (width.clone(), icons.clone(), label_width.clone());
            Memo::new(move || ((width.get() - icons.get() - label_width.get()) / 2.0).round())
        };
        {
            let content_x = content_x.clone();
            check.x.bind(move || content_x.get());
        }
        {
            let (content_x, icons) = (content_x.clone(), icons.clone());
            label.x.bind(move || content_x.get() + icons.get());
        }
        {
            let label_width = label_width.clone();
            label.width.bind(move || label_width.get());
        }
        {
            let height = segment.height.clone();
            label.height.bind(move || height.get());
        }
        let accessible = segment.accessible();
        accessible.role.set(Role::Tab);
        accessible.name.set(option.label.clone());
        {
            let selected = selected.clone();
            accessible.states.bind(move || {
                if selected.get() {
                    States(States::SELECTABLE.0 | States::SELECTED.0)
                } else {
                    States::SELECTABLE
                }
            });
        }
        naturals.push(natural);
        widths.push(width);
        segments.push(Segment {
            item: segment.item.clone(),
            interaction,
        });
    }
    // The group's natural width (`naturalWidth`).
    {
        let (naturals, spacing) = (naturals.clone(), spacing.clone());
        root.implicit_width.bind(move || {
            naturals.iter().map(Memo::get).sum::<f32>()
                + spacing.get() * count.saturating_sub(1) as f32
        });
    }
    // The buttons in a row, centred in the control's width (the width is the natural one at the row's end).
    let start: Memo<f32> = {
        let (widths, spacing, width) = (widths.clone(), spacing.clone(), root.width.clone());
        Memo::new(move || {
            let total = widths.iter().map(Memo::get).sum::<f32>()
                + spacing.get() * count.saturating_sub(1) as f32;
            ((width.get() - total) / 2.0).round()
        })
    };
    for (index, segment) in segments.iter().enumerate() {
        let (start, before, spacing) = (start.clone(), widths[..index].to_vec(), spacing.clone());
        segment.item.x.bind(move || {
            start.get()
                + before
                    .iter()
                    .map(|width| width.get() + spacing.get())
                    .sum::<f32>()
        });
    }
    (root, segments)
}

impl Control for ChoiceControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        match self.style {
            ChoiceStyle::Menu => Placement::Trailing,
            ChoiceStyle::Segmented => Placement::Adaptive,
        }
    }

    fn set_compact(&self, compact: Memo<bool>) {
        self.compact.bind(move || compact.get());
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn activate(&self) {
        if self.style == ChoiceStyle::Menu {
            if !self.enabled.get_untracked() {
                return;
            }
            let labels = self.options.iter().map(|o| o.label.clone()).collect();
            let selected = index_of(&self.options, &self.value.value().get_untracked());
            let (value, options) = (self.value.clone(), self.options.clone());
            self.overlay.menu(
                &self.root,
                labels,
                selected,
                Box::new(move |index| {
                    if let Some(option) = options.get(index) {
                        let _ = value.set(option.value.clone());
                    }
                }),
            );
        }
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        // A dropdown's button is its part (the layout report and the rig tests name it, as the device pages' own
        // dropdowns do); a button group's are its segments.
        if self.style == ChoiceStyle::Menu {
            return vec![("dropdown", self.root.clone())];
        }
        const NAMES: [&str; 8] = [
            "segment0", "segment1", "segment2", "segment3", "segment4", "segment5", "segment6",
            "segment7",
        ];
        self.segments
            .iter()
            .zip(NAMES)
            .map(|(segment, name)| (name, segment.clone()))
            .collect()
    }
}
