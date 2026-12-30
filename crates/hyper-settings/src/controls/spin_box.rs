// Ported from DankMaterialShell (MIT):
//   quickshell/DCommon/Widgets/DNumberStepper.qml
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: a number field between − and + buttons for a number. Kept from the build of 26 December (its spin_box.rs).
//
// Owner: settings-core.

use std::rc::Rc;

use hypertk::a11y::{NumericValue, Role};
use hypertk::text::Weight;
use hypertk::{HAlign, Item, Memo, TextInput};

use super::parts::Parts;
use super::{
    Control, ControlContext, NumberParams, Placement, format_number, number_of, number_variant,
    parse_number, snap,
};
use crate::style;
use crate::theme::roles;

/// The field's width between the buttons (dp).
pub(crate) const FIELD_WIDTH: f32 = 104.0;
/// The gap between the field and each button (dp).
const GAP: f32 = 4.0;

/// The numeric field with − and + of a spin box, on any value (a key, a tuple's member, a list entry's field).
pub(crate) struct NumberBox {
    pub item: Item,
    pub decrement: Item,
    pub increment: Item,
    pub field: Item,
    pub input: TextInput,
}

/// Builds a number box showing `value` and calling `write` with each new number (stepped, typed and clamped).
pub(crate) fn number_box(
    kit: &Parts,
    params: NumberParams,
    value: Memo<f64>,
    write: Rc<dyn Fn(f64)>,
    enabled: Memo<bool>,
    name: &str,
) -> NumberBox {
    let item = Item::new();
    let (decrement, _, minus) = kit.icon_button(
        "remove",
        &format!("Decrease {name}"),
        roles::ON_SURFACE_VARIANT,
        Some(enabled.clone()),
    );
    let (increment, _, plus) = kit.icon_button(
        "add",
        &format!("Increase {name}"),
        roles::ON_SURFACE_VARIANT,
        Some(enabled.clone()),
    );
    let field = kit.field(false, None);
    field.input.horizontal_alignment.set(HAlign::Center);
    field
        .input
        .font_weight
        .set(Weight(style::LABEL_DRAWN_WEIGHT));
    kit.bind_px(&field.frame.width, FIELD_WIDTH);
    {
        let enabled = enabled.clone();
        field.input.read_only.bind(move || !enabled.get());
    }
    item.add_child(&decrement);
    item.add_child(&field.item);
    item.add_child(&increment);
    {
        let (width, gap) = (decrement.width.clone(), kit.px(GAP));
        field.item.x.bind(move || width.get() + gap.get());
    }
    {
        let (x, width, gap) = (field.item.x.clone(), field.item.width.clone(), kit.px(GAP));
        increment.x.bind(move || x.get() + width.get() + gap.get());
    }
    {
        let (x, width) = (increment.x.clone(), increment.width.clone());
        item.implicit_width.bind(move || x.get() + width.get());
    }
    {
        let height = field.item.height.clone();
        item.implicit_height.bind(move || height.get());
    }
    for button in [&decrement, &increment] {
        let (height, own) = (item.height.clone(), button.height.clone());
        button
            .y
            .bind(move || ((height.get() - own.get()) / 2.0).round());
    }
    // The text follows the value while the field is not being edited.
    let input = field.input.clone();
    {
        let (value, params, input) = (value.clone(), params.clone(), input.clone());
        let focus = input.active_focus();
        item.scope().effect(move || {
            let text = format_number(value.get(), &params);
            if !focus.get() {
                input.text.set(text);
            }
        });
    }
    let step = |direction: f64| {
        let (value, params, write) = (value.clone(), params.clone(), write.clone());
        move |_: &()| {
            let current = value.get_untracked();
            write(snap(current + direction * params.step, &params));
        }
    };
    minus.clicked.connect(step(-1.0)).detach();
    plus.clicked.connect(step(1.0)).detach();
    {
        let (value, params, write, text) = (
            value.clone(),
            params.clone(),
            write.clone(),
            input.text.clone(),
        );
        input
            .editing_finished
            .connect(move |()| {
                if let Some(number) = parse_number(&text.get_untracked(), &params) {
                    let number = snap(number, &params);
                    if number != value.get_untracked() {
                        write(number);
                    }
                }
                text.set(format_number(value.get_untracked(), &params));
            })
            .detach();
    }
    let accessible = item.accessible();
    accessible.role.set(Role::SpinButton);
    accessible.name.set(name.to_owned());
    {
        let (value, params) = (value.clone(), params.clone());
        accessible.numeric.bind(move || {
            Some(NumericValue {
                value: value.get(),
                min: (params.min > f64::MIN).then_some(params.min),
                max: (params.max < f64::MAX).then_some(params.max),
                step: Some(params.step),
            })
        });
    }
    {
        let (value, params) = (value.clone(), params.clone());
        accessible
            .value
            .bind(move || Some(format_number(value.get(), &params)));
    }
    NumberBox {
        item,
        decrement,
        increment,
        field: field.item.clone(),
        input,
    }
}

/// A spin box (numeric outlined field with decrement and increment buttons) for a number.
pub struct SpinBoxControl {
    root: Item,
    number: NumberBox,
    text: Memo<String>,
}

impl SpinBoxControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext, params: NumberParams) -> Rc<SpinBoxControl> {
        let kit = context.parts();
        let value = {
            let value = context.value.value();
            Memo::new(move || number_of(&value.get()).unwrap_or(0.0))
        };
        let write: Rc<dyn Fn(f64)> = {
            let key = context.value.clone();
            Rc::new(move |number| {
                if let Some(variant) = number_variant(key.info(), number) {
                    let _ = key.set(variant);
                }
            })
        };
        let number = number_box(
            &kit,
            params.clone(),
            value.clone(),
            write,
            context.enabled.clone(),
            &context.label,
        );
        let root = number.item.clone();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let text = Memo::new(move || format_number(value.get(), &params));
        Rc::new(SpinBoxControl { root, number, text })
    }
}

impl Control for SpinBoxControl {
    fn item(&self) -> &Item {
        &self.root
    }

    fn placement(&self) -> Placement {
        Placement::Trailing
    }

    fn value_text(&self) -> Memo<String> {
        self.text.clone()
    }

    fn parts(&self) -> Vec<(&'static str, Item)> {
        vec![
            ("decrement", self.number.decrement.clone()),
            ("field", self.number.field.clone()),
            ("increment", self.number.increment.clone()),
        ]
    }
}
