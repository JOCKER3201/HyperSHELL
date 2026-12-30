// hyper-shell, no QML counterpart: HyperWM's gradient (`(axd)`): colour swatches with add and remove, and the angle (docs/SETTINGS.md section 6.4; kept from the build of 26 December).
//
// Owner: settings-core.

use std::cell::RefCell;
use std::rc::Rc;

use hypertk::a11y::Role;
use hypertk::core::geom::Color;
use hypertk::dconf::{Variant, VariantType};
use hypertk::{Item, Memo, VAlign};

use super::color::{open_color_dialog, swatch};
use super::parts::clickable;
use super::spin_box::{NumberBox, number_box};
use super::{Control, ControlContext, NumberParams, Placement, Unit, format_number};
use crate::data::BoundValue;
use crate::data::schema::{ColorEncoding, integer_of};
use crate::style;
use crate::theme::{argb_of_color, color_of_argb_alpha, roles};

/// A gradient value: its colours (`0xAARRGGBB`) and angle (degrees).
pub(crate) fn gradient_of(value: &Variant) -> (Vec<u32>, f64) {
    let Variant::Tuple(items) = value else {
        return (Vec::new(), 0.0);
    };
    let colors = match items.first() {
        Some(Variant::Array(_, colors)) => colors
            .iter()
            .filter_map(integer_of)
            .map(|c| (c & 0xffff_ffff) as u32)
            .collect(),
        _ => Vec::new(),
    };
    let angle = items.get(1).and_then(Variant::as_f64).unwrap_or(0.0);
    (colors, angle)
}

/// A gradient as a value (`(axd)`).
pub(crate) fn gradient_value(colors: &[u32], angle: f64) -> Variant {
    Variant::Tuple(vec![
        Variant::Array(
            VariantType::new("x").expect("a type"),
            colors
                .iter()
                .map(|c| Variant::Int64(i64::from(*c)))
                .collect(),
        ),
        Variant::Double(angle),
    ])
}

/// The angle's parameters: 0–360 degrees, step 1.
fn angle_params() -> NumberParams {
    NumberParams {
        min: 0.0,
        max: 360.0,
        step: 1.0,
        decimals: 0,
        integer: false,
        unit: Unit::Degrees,
    }
}

/// HyperWM's gradient (`(axd)`): colour swatches with add and remove, and the angle.
pub struct GradientControl {
    root: Item,
    text: Memo<String>,
    add: Item,
    remove: Item,
    angle: NumberBox,
}

impl GradientControl {
    /// Builds the control on the context's key.
    pub fn new(context: &ControlContext) -> Rc<GradientControl> {
        let kit = context.parts();
        let root = Item::new();
        {
            let enabled = context.enabled.clone();
            root.enabled.bind(move || enabled.get());
        }
        let gradient = {
            let value = context.value.value();
            Memo::new(move || gradient_of(&value.get()))
        };
        let write = {
            let key: BoundValue = context.value.clone();
            Rc::new(move |colors: Vec<u32>, angle: f64| {
                if let Err(error) = key.set(gradient_value(&colors, angle)) {
                    log::debug!("settings: {}: {error}", key.info().key.path());
                }
            })
        };
        // The swatches' row, rebuilt when the colours change.
        let row = Item::new();
        root.add_child(&row);
        kit.bind_px(&row.height, 48.0);
        {
            let width = root.width.clone();
            row.width.bind(move || width.get());
        }
        let swatches: Rc<RefCell<Vec<Item>>> = Rc::default();
        let (add, _, plus) = kit.icon_button(
            "add",
            "Add a colour",
            roles::ON_SURFACE_VARIANT,
            Some(context.enabled.clone()),
        );
        let can_remove = {
            let gradient = gradient.clone();
            let enabled = context.enabled.clone();
            Memo::new(move || enabled.get() && gradient.get().0.len() > 1)
        };
        let (remove, _, minus) = kit.icon_button(
            "remove",
            "Remove the last colour",
            roles::ON_SURFACE_VARIANT,
            Some(can_remove),
        );
        row.add_child(&add);
        row.add_child(&remove);
        let step = kit.px(48.0);
        {
            let (gradient, row_item, swatches, kit, write, overlay, label, add, remove, step) = (
                gradient.clone(),
                row.clone(),
                swatches.clone(),
                kit.clone(),
                write.clone(),
                context.page.overlay.clone(),
                context.label.clone(),
                add.clone(),
                remove.clone(),
                step.clone(),
            );
            let enabled = context.enabled.clone();
            root.scope().effect(move || {
                let (colors, _) = gradient.get();
                hypertk::untracked(|| {
                    for old in swatches.borrow_mut().drain(..) {
                        old.destroy();
                    }
                    for (index, argb) in colors.iter().enumerate() {
                        let color = color_of_argb_alpha(*argb);
                        let shown = Memo::new(move || Some(color));
                        let item = swatch(&kit, shown, style::SWATCH);
                        row_item.add_child(&item);
                        {
                            let step = step.clone();
                            item.x.bind(move || index as f32 * step.get());
                        }
                        item.anchors()
                            .vertical_center(Some(row_item.vertical_center()));
                        let interaction = clickable(&item, Some(enabled.clone()));
                        {
                            let (kit, overlay, label, gradient, write) = (
                                kit.clone(),
                                overlay.clone(),
                                label.clone(),
                                gradient.clone(),
                                write.clone(),
                            );
                            interaction
                                .clicked
                                .connect(move |()| {
                                    let write = write.clone();
                                    let gradient = gradient.clone();
                                    let done: Rc<dyn Fn(Option<Color>)> = Rc::new(move |picked| {
                                        let Some(picked) = picked else {
                                            return;
                                        };
                                        let (mut colors, angle) = gradient.get_untracked();
                                        if let Some(slot) = colors.get_mut(index) {
                                            *slot = argb_of_color(picked);
                                        }
                                        write(colors, angle);
                                    });
                                    open_color_dialog(
                                        &kit,
                                        &overlay,
                                        &label,
                                        color,
                                        ColorEncoding::Argb,
                                        false,
                                        done,
                                    );
                                })
                                .detach();
                        }
                        let accessible = item.accessible();
                        accessible.role.set(Role::Button);
                        accessible.name.set(format!("Colour {}", index + 1));
                        accessible.value.set(Some(format!("#{argb:08X}")));
                        swatches.borrow_mut().push(item);
                    }
                    let count = colors.len() as f32;
                    {
                        let step = step.clone();
                        add.x.bind(move || count * step.get());
                    }
                    {
                        let step = step.clone();
                        remove.x.bind(move || (count + 1.0) * step.get());
                    }
                });
            });
        }
        {
            let (gradient, write) = (gradient.clone(), write.clone());
            plus.clicked
                .connect(move |()| {
                    let (mut colors, angle) = gradient.get_untracked();
                    let next = colors.last().copied().unwrap_or(0xffff_ffff);
                    colors.push(next);
                    write(colors, angle);
                })
                .detach();
        }
        {
            let (gradient, write) = (gradient.clone(), write.clone());
            minus
                .clicked
                .connect(move |()| {
                    let (mut colors, angle) = gradient.get_untracked();
                    if colors.len() > 1 {
                        colors.pop();
                        write(colors, angle);
                    }
                })
                .detach();
        }
        // The angle.
        let angle_row = Item::new();
        root.add_child(&angle_row);
        {
            let (y, height, gap) = (row.y.clone(), row.height.clone(), kit.px(8.0));
            angle_row.y.bind(move || y.get() + height.get() + gap.get());
        }
        let name = kit.text(style::BODY_MEDIUM, roles::ON_SURFACE_VARIANT, "Angle");
        angle_row.add_child(&name);
        name.vertical_alignment.set(VAlign::Center);
        let angle_value = {
            let gradient = gradient.clone();
            Memo::new(move || gradient.get().1)
        };
        let angle = number_box(
            &kit,
            angle_params(),
            angle_value,
            {
                let (gradient, write) = (gradient.clone(), write.clone());
                Rc::new(move |angle: f64| {
                    let (colors, _) = gradient.get_untracked();
                    write(colors, angle);
                })
            },
            context.enabled.clone(),
            "Angle",
        );
        angle_row.add_child(&angle.item);
        {
            let (width, sixteen) = (name.implicit_width.clone(), kit.px(16.0));
            angle.item.x.bind(move || width.get() + sixteen.get());
        }
        {
            let height = angle.item.height.clone();
            angle_row.implicit_height.bind(move || height.get());
            let height = angle_row.height.clone();
            name.height.bind(move || height.get());
        }
        {
            let (y, height) = (angle_row.y.clone(), angle_row.height.clone());
            root.implicit_height.bind(move || y.get() + height.get());
        }
        kit.bind_px(&root.implicit_width, 320.0);
        let text = {
            let gradient = gradient.clone();
            Memo::new(move || {
                let (colors, angle) = gradient.get();
                format!(
                    "{} colours, {}",
                    colors.len(),
                    format_number(angle, &angle_params())
                )
            })
        };
        let accessible = root.accessible();
        accessible.role.set(Role::Group);
        accessible.name.set(context.label.clone());
        Rc::new(GradientControl {
            root,
            text,
            add,
            remove,
            angle,
        })
    }
}

impl Control for GradientControl {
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
        vec![
            ("add", self.add.clone()),
            ("remove", self.remove.clone()),
            ("decrement", self.angle.decrement.clone()),
            ("increment", self.angle.increment.clone()),
        ]
    }
}
