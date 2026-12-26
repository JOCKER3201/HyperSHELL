// hyper-shell, no QML counterpart: one of several values: an exposed dropdown menu or segmented buttons (docs/SETTINGS.md section 9.4).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::core::geom::Color;
use hypertk::dconf::Variant;
use hypertk::text::Elide;
use hypertk::{HAlign, Item, Memo, Rectangle, VAlign};

use super::kit::{Kit, clickable};
use super::{ChoiceOption, ChoiceStyle, Control, ControlContext, Placement};
use crate::overlay::Overlay;
use crate::store::KeyValue;
use crate::style;
use crate::theme::{Theme, roles};

/// The current option's index, `None` when the value is none of them.
fn index_of(options: &[ChoiceOption], value: &Variant) -> Option<usize> {
    options.iter().position(|option| option.value == *value)
}

/// One of several values: an exposed dropdown menu or segmented buttons.
pub struct ChoiceControl {
    root: Item,
    style: ChoiceStyle,
    value: KeyValue,
    options: Vec<ChoiceOption>,
    enabled: Memo<bool>,
    overlay: Rc<Overlay>,
    text: Memo<String>,
    segments: Vec<Item>,
}

impl ChoiceControl {
    /// Builds the control on the context's key.
    pub fn new(
        context: &ControlContext,
        options: Vec<ChoiceOption>,
        style: ChoiceStyle,
    ) -> Rc<ChoiceControl> {
        let kit = context.kit();
        let current = {
            let (value, options) = (context.value.value(), options.clone());
            Memo::new(move || index_of(&options, &value.get()))
        };
        let text = {
            let (value, options, current) =
                (context.value.value(), options.clone(), current.clone());
            Memo::new(move || match current.get() {
                Some(index) => options[index].label.clone(),
                None => value.get().print(false),
            })
        };
        let (root, segments) = match style {
            ChoiceStyle::Menu => (menu_button(&kit, context, text.clone()), Vec::new()),
            ChoiceStyle::Segmented => segmented(&kit, context, &options, current.clone()),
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
            segments: segments.clone(),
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
                    let interaction = clickable(segment, Some(context.enabled.clone()));
                    kit.state_layer(segment, roles::ON_SURFACE, &interaction);
                    let weak = Rc::downgrade(&control);
                    interaction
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
        self.overlay
            .menu(&self.root, labels, selected, move |index| {
                if let Some(control) = weak.upgrade() {
                    control.pick(index);
                }
            });
    }
}

/// The exposed dropdown: the current label and `arrow_drop_down` (48 dp high, radius 4).
fn menu_button(kit: &Kit, context: &ControlContext, text: Memo<String>) -> Item {
    let root = Rectangle::new();
    root.color.set(Color::TRANSPARENT);
    kit.bind_px(&root.radius, style::FIELD_RADIUS);
    kit.bind_px(&root.implicit_height, 48.0);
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

/// Connected segmented buttons (40 dp high) filling the width: the selected one `secondaryContainer` with a check.
fn segmented(
    kit: &Kit,
    context: &ControlContext,
    options: &[ChoiceOption],
    current: Memo<Option<usize>>,
) -> (Item, Vec<Item>) {
    let root = Item::new();
    kit.bind_px(&root.implicit_height, style::BUTTON_HEIGHT);
    kit.bind_px(&root.implicit_width, 320.0);
    let count = options.len().max(1);
    let mut segments = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let segment = Rectangle::new();
        root.add_child(&segment);
        {
            let width = root.width.clone();
            segment
                .x
                .bind(move || (width.get() * index as f32 / count as f32).round());
            let width = root.width.clone();
            segment.width.bind(move || {
                (width.get() * (index + 1) as f32 / count as f32).round()
                    - (width.get() * index as f32 / count as f32).round()
            });
        }
        {
            let height = root.height.clone();
            segment.height.bind(move || height.get());
        }
        let radius = kit.px(20.0);
        if index == 0 {
            let radius = radius.clone();
            segment.top_left_radius.bind(move || radius.get());
            let radius = kit.px(20.0);
            segment.bottom_left_radius.bind(move || radius.get());
        }
        if index + 1 == options.len() {
            let radius = radius.clone();
            segment.top_right_radius.bind(move || radius.get());
            let radius = kit.px(20.0);
            segment.bottom_right_radius.bind(move || radius.get());
        }
        kit.bind_px(&segment.border_width, 1.0);
        kit.bind_color(&segment.border_color, roles::OUTLINE, None);
        let selected = {
            let current = current.clone();
            Memo::new(move || current.get() == Some(index))
        };
        {
            let (selected, color) = (
                selected.clone(),
                kit.theme.color(roles::SECONDARY_CONTAINER),
            );
            segment.color.bind(move || {
                if selected.get() {
                    color.get()
                } else {
                    Color::TRANSPARENT
                }
            });
        }
        let label = kit.text(style::LABEL_LARGE, roles::ON_SURFACE, &option.label);
        segment.add_child(&label);
        label.elide.set(Elide::End);
        label.vertical_alignment.set(VAlign::Center);
        label.horizontal_alignment.set(HAlign::Center);
        {
            let (selected, on, off) = (
                selected.clone(),
                kit.theme.color(roles::ON_SECONDARY_CONTAINER),
                kit.theme.color(roles::ON_SURFACE),
            );
            label
                .color
                .bind(move || if selected.get() { on.get() } else { off.get() });
        }
        let check = kit.style.icon("check", 18.0);
        segment.add_child(&check);
        kit.bind_color(&check.color, roles::ON_SECONDARY_CONTAINER, None);
        {
            let selected = selected.clone();
            check.visible.bind(move || selected.get());
        }
        check
            .anchors()
            .vertical_center(Some(segment.vertical_center()));
        // The check and the label centred together.
        {
            let (width, natural, check_width, selected, gap) = (
                segment.width.clone(),
                label.implicit_width.clone(),
                check.width.clone(),
                selected.clone(),
                kit.px(8.0),
            );
            check.x.bind(move || {
                let total = natural.get()
                    + if selected.get() {
                        check_width.get() + gap.get()
                    } else {
                        0.0
                    };
                ((width.get() - total) / 2.0).max(0.0).round()
            });
        }
        {
            let (check_x, check_width, selected, gap, width, natural) = (
                check.x.clone(),
                check.width.clone(),
                selected.clone(),
                kit.px(8.0),
                segment.width.clone(),
                label.implicit_width.clone(),
            );
            label.x.bind(move || {
                if selected.get() {
                    check_x.get() + check_width.get() + gap.get()
                } else {
                    ((width.get() - natural.get()) / 2.0).max(0.0).round()
                }
            });
        }
        {
            let (width, x) = (segment.width.clone(), label.x.clone());
            label.width.bind(move || (width.get() - x.get()).max(0.0));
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
        segments.push(segment.item.clone());
    }
    let _ = (context, Theme::with_alpha);
    (root, segments)
}

impl Control for ChoiceControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        match self.style {
            ChoiceStyle::Menu => Placement::Trailing,
            ChoiceStyle::Segmented => Placement::Below,
        }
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
            self.overlay
                .menu(&self.root, labels, selected, move |index| {
                    if let Some(option) = options.get(index) {
                        let _ = value.set(option.value.clone());
                    }
                });
        }
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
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
