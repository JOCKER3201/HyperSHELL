// hyper-shell, no QML counterpart: the numbers of a tuple (gaps: top, right, bottom, left with a link toggle; vec2: x, y) (docs/SETTINGS.md section 6.4; kept from the build of 26 December).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::{Role, States};
use hypertk::dconf::Variant;
use hypertk::{Item, Memo, Prop};

use super::spin_box::{NumberBox, number_box};
use super::{
    Control, ControlContext, Placement, TupleField, format_number, number_of, number_of_type,
};
use crate::style;
use crate::theme::roles;

/// The numbers of a tuple value.
pub(crate) fn numbers_of(value: &Variant) -> Vec<f64> {
    match value {
        Variant::Tuple(items) => items
            .iter()
            .map(|item| number_of(item).unwrap_or(0.0))
            .collect(),
        _ => Vec::new(),
    }
}

/// The numbers of a tuple of `types` (the members' GVariant types) as a value.
pub(crate) fn tuple_value(types: &[String], numbers: &[f64]) -> Option<Variant> {
    types
        .iter()
        .zip(numbers)
        .map(|(value_type, number)| number_of_type(value_type, *number))
        .collect::<Option<Vec<_>>>()
        .map(Variant::Tuple)
}

/// The numbers of a tuple (gaps: top, right, bottom, left with a link toggle; vec2: x, y).
pub struct TupleControl {
    root: Item,
    text: Memo<String>,
    boxes: Vec<NumberBox>,
    link: Option<Item>,
}

impl TupleControl {
    /// Builds the control on the context's key.
    pub fn new(
        context: &ControlContext,
        fields: Vec<TupleField>,
        linked: bool,
    ) -> Rc<TupleControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let types: Vec<String> = context
            .value
            .info()
            .value_type
            .items()
            .unwrap_or_default()
            .iter()
            .map(|item| item.as_str().to_owned())
            .collect();
        let numbers = {
            let value = context.value.value();
            Memo::new(move || numbers_of(&value.get()))
        };
        // Initially linked when all four are equal.
        let initial = numbers.get_untracked();
        let link_state =
            Prop::new(linked && !initial.is_empty() && initial.iter().all(|n| *n == initial[0]));
        let link = linked.then(|| {
            let state = link_state.clone();
            let (item, glyph, interaction) = kit.icon_button(
                "link",
                "Link the values",
                roles::ON_SURFACE_VARIANT,
                Some(context.enabled.clone()),
            );
            {
                let state = state.clone();
                glyph.source.bind(move || {
                    hypertk::IconSource::Symbol(
                        if state.get() { "link" } else { "link_off" }.to_owned(),
                    )
                });
            }
            {
                let (state, primary, muted) = (
                    state.clone(),
                    kit.theme.color(roles::PRIMARY),
                    kit.theme.color(roles::ON_SURFACE_VARIANT),
                );
                glyph.color.bind(move || {
                    if state.get() {
                        primary.get()
                    } else {
                        muted.get()
                    }
                });
            }
            {
                let state = state.clone();
                interaction
                    .clicked
                    .connect(move |()| state.update(|on| *on = !*on))
                    .detach();
            }
            {
                let state = state.clone();
                item.accessible().states.bind(move || {
                    if state.get() {
                        States(States::CHECKABLE.0 | States::CHECKED.0)
                    } else {
                        States::CHECKABLE
                    }
                });
            }
            item.accessible().role.set(Role::ToggleButton);
            root.add_child(&item);
            item
        });
        let start = match &link {
            Some(link) => {
                let (width, gap) = (link.width.clone(), kit.px(8.0));
                Memo::new(move || width.get() + gap.get())
            }
            None => Memo::new(|| 0.0),
        };
        let gap = kit.px(16.0);
        let label_height = kit.px(style::BODY_SMALL.1);
        let mut boxes = Vec::new();
        let mut cells: Vec<Item> = Vec::new();
        for (index, field) in fields.iter().enumerate() {
            let cell = Item::new();
            root.add_child(&cell);
            let label = kit.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, &field.label);
            cell.add_child(&label);
            if link.is_some() {
                // Linked, one field stands for every side: the first cell says so and the others are hidden.
                let state = link_state.clone();
                label.visible.bind({
                    let state = state.clone();
                    move || !(index == 0 && state.get())
                });
                if index == 0 {
                    let all = kit.text(style::BODY_SMALL, roles::ON_SURFACE_VARIANT, "All sides");
                    cell.add_child(&all);
                    all.visible.bind(move || state.get());
                } else {
                    cell.visible.bind(move || !state.get());
                }
            }
            let value = {
                let numbers = numbers.clone();
                Memo::new(move || numbers.get().get(index).copied().unwrap_or(0.0))
            };
            let write: Rc<dyn Fn(f64)> = {
                let (numbers, key, types, link_state) = (
                    numbers.clone(),
                    context.value.clone(),
                    types.clone(),
                    link_state.clone(),
                );
                Rc::new(move |number| {
                    let mut next = numbers.get_untracked();
                    if next.len() < types.len() {
                        next.resize(types.len(), 0.0);
                    }
                    if link_state.get_untracked() {
                        next.iter_mut().for_each(|n| *n = number);
                    } else if let Some(slot) = next.get_mut(index) {
                        *slot = number;
                    }
                    if let Some(value) = tuple_value(&types, &next)
                        && let Err(error) = key.set(value)
                    {
                        log::debug!("settings: {}: {error}", key.info().key.path());
                    }
                })
            };
            let number = number_box(
                &kit,
                field.params.clone(),
                value,
                write,
                context.enabled.clone(),
                &format!("{} {}", context.label, field.label),
            );
            cell.add_child(&number.item);
            {
                let label_height = label_height.clone();
                number.item.y.bind(move || label_height.get());
            }
            {
                let width = number.item.width.clone();
                cell.width.bind(move || width.get());
            }
            {
                let (height, label_height) = (number.item.height.clone(), label_height.clone());
                cell.height.bind(move || height.get() + label_height.get());
            }
            boxes.push(number);
            cells.push(cell);
        }
        // Cells flow in rows after the link toggle.
        let columns = {
            let (width, start, gap, cell_width) = (
                root.width.clone(),
                start.clone(),
                gap.clone(),
                cells.first().map(|cell| cell.width.clone()),
            );
            let count = cells.len().max(1);
            Memo::new(move || {
                let cell = cell_width.as_ref().map_or(1.0, Prop::get).max(1.0);
                let available = width.get() - start.get() + gap.get();
                ((available / (cell + gap.get())).floor() as usize).clamp(1, count)
            })
        };
        for (index, cell) in cells.iter().enumerate() {
            {
                let (columns, start, gap, width) = (
                    columns.clone(),
                    start.clone(),
                    gap.clone(),
                    cell.width.clone(),
                );
                cell.x.bind(move || {
                    let column = index % columns.get();
                    start.get() + column as f32 * (width.get() + gap.get())
                });
            }
            let (columns, gap, height) = (columns.clone(), kit.px(8.0), cell.height.clone());
            cell.y.bind(move || {
                let row = index / columns.get();
                row as f32 * (height.get() + gap.get())
            });
        }
        if let (Some(link), Some(first)) = (&link, cells.first()) {
            let (height, label_height, own) = (
                first.height.clone(),
                label_height.clone(),
                link.height.clone(),
            );
            link.y.bind(move || {
                label_height.get() + (height.get() - label_height.get() - own.get()) / 2.0
            });
        }
        {
            let (columns, count, height, gap, state, linkable) = (
                columns.clone(),
                cells.len(),
                cells.first().map(|cell| cell.height.clone()),
                kit.px(8.0),
                link_state.clone(),
                link.is_some(),
            );
            root.implicit_height.bind(move || {
                let shown = if linkable && state.get() { 1 } else { count };
                let rows = shown.div_ceil(columns.get());
                let cell = height.as_ref().map_or(0.0, Prop::get);
                rows as f32 * cell + rows.saturating_sub(1) as f32 * gap.get()
            });
        }
        kit.bind_px(&root.implicit_width, 440.0);
        let text = {
            let numbers = numbers.clone();
            let params: Vec<_> = fields.iter().map(|field| field.params.clone()).collect();
            Memo::new(move || {
                numbers
                    .get()
                    .iter()
                    .zip(&params)
                    .map(|(number, params)| format_number(*number, params))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        };
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(context.label.clone());
        Rc::new(TupleControl {
            root,
            text,
            boxes,
            link,
        })
    }
}

impl Control for TupleControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Below
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        const DECREMENT: [&str; 4] = ["decrement0", "decrement1", "decrement2", "decrement3"];
        const INCREMENT: [&str; 4] = ["increment0", "increment1", "increment2", "increment3"];
        let mut parts: Vec<(&'static str, Item)> = self
            .boxes
            .iter()
            .zip(DECREMENT.iter().zip(INCREMENT))
            .flat_map(|(number, (minus, plus))| {
                [
                    (*minus, number.decrement.clone()),
                    (plus, number.increment.clone()),
                ]
            })
            .collect();
        if let Some(link) = &self.link {
            parts.push(("link", link.clone()));
        }
        parts
    }
}
