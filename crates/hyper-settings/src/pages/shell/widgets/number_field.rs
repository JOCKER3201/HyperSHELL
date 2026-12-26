// hyper-shell, no QML counterpart: a numeric field between "remove" and "add" icon buttons for a number that is not a
// key of its own (a display's diagonal inside the `displays` dictionary), looking and behaving as the controls' spin
// box does (docs/SETTINGS.md section 9.1).
//
// Owner: settings-pages-shell.

use std::rc::Rc;

use hypertk::a11y::{NumericValue, Role};
use hypertk::text::Weight;
use hypertk::{HAlign, Item, Memo, TextInput};

use crate::controls::kit::Kit;
use crate::controls::{NumberParams, format_number, parse_number, snap};
use crate::style;
use crate::theme::roles;

/// The field's width between the buttons (dp).
const FIELD_WIDTH: f32 = 104.0;
/// The gap between the field and each button (dp).
const GAP: f32 = 4.0;

/// The pieces of a number box.
pub(super) struct NumberBox {
    pub item: Item,
    pub decrement: Item,
    pub increment: Item,
    pub input: TextInput,
}

/// A number box showing `value` and calling `write` with each new number (stepped, or typed and confirmed with Return
/// or by leaving the field; snapped to the parameters). A number equal to the shown one is not written.
pub(super) fn number_box(
    kit: &Kit,
    params: NumberParams,
    value: Memo<f64>,
    write: Rc<dyn Fn(f64)>,
    name: &str,
) -> NumberBox {
    let item = Item::new();
    let (decrement, _, minus) = kit.icon_button(
        "remove",
        &format!("Decrease {name}"),
        roles::ON_SURFACE_VARIANT,
        None,
    );
    let (increment, _, plus) = kit.icon_button(
        "add",
        &format!("Increase {name}"),
        roles::ON_SURFACE_VARIANT,
        None,
    );
    let field = kit.field(false, None);
    field.input.horizontal_alignment.set(HAlign::Center);
    field
        .input
        .font_weight
        .set(Weight(style::LABEL_DRAWN_WEIGHT));
    kit.bind_px(&field.frame.width, FIELD_WIDTH);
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
                min: Some(params.min),
                max: Some(params.max),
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
        input,
    }
}
